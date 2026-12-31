//! Explicit target-scoped desktop input; no shell, raw command or implicit focus.
mod pointer;

use crate::{ToolError, ToolOutput, desktop};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::{sleep, timeout},
};

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Point {
    x: i64,
    y: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum Delivery {
    #[default]
    Foreground,
    Background,
}

#[derive(Debug, Clone, Copy, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum Button {
    #[default]
    Left,
    Middle,
    Right,
}
impl Button {
    fn code(self) -> u32 {
        match self {
            Self::Left => 272,
            Self::Middle => 274,
            Self::Right => 273,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveArgs {
    window_id: String,
    snapshot_id: String,
    point: Point,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClickArgs {
    window_id: String,
    snapshot_id: String,
    point: Point,
    #[serde(default)]
    button: Button,
    #[serde(default = "one")]
    count: u32,
}
fn one() -> u32 {
    1
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DragArgs {
    window_id: String,
    snapshot_id: String,
    points: Vec<Point>,
    duration_ms: u32,
    #[serde(default)]
    button: Button,
}
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Axis {
    Vertical,
    Horizontal,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ScrollArgs {
    window_id: String,
    snapshot_id: String,
    point: Point,
    axis: Axis,
    amount: i32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TextArgs {
    window_id: String,
    text: String,
    #[serde(default)]
    delivery: Delivery,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Modifier {
    Ctrl,
    Shift,
    Alt,
    Logo,
}
impl Modifier {
    fn wtype(self) -> &'static str {
        match self {
            Self::Ctrl => "ctrl",
            Self::Shift => "shift",
            Self::Alt => "alt",
            Self::Logo => "logo",
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyArgs {
    window_id: String,
    key: String,
    #[serde(default)]
    modifiers: Vec<Modifier>,
    #[serde(default)]
    delivery: Delivery,
    #[serde(default)]
    allow_submit: bool,
}

fn parse<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, ToolError> {
    // Do not include untrusted text or names in parser errors.
    serde_json::from_value(v)
        .map_err(|_| ToolError::new("invalid_argument", "Invalid input arguments"))
}
fn invalid(msg: &str) -> ToolError {
    ToolError::new("invalid_argument", msg)
}
fn uncertain(msg: &str) -> ToolError {
    ToolError::new("uncertain_effect", msg)
}
fn stale(msg: &str) -> ToolError {
    ToolError::new("stale", msg)
}
fn unsupported(msg: &str) -> ToolError {
    ToolError::new("unsupported", msg)
}
fn cancellation_status(requested: bool, possible_effect: bool) -> Result<(), ToolError> {
    if requested {
        return Err(if possible_effect {
            uncertain("Cancellation requested after possible input; observe before retrying")
        } else {
            ToolError::new("cancelled", "Cancellation requested before input dispatch")
        });
    }
    Ok(())
}
fn ensure_not_cancelled(possible_effect: bool) -> Result<(), ToolError> {
    cancellation_status(crate::cancellation_requested(), possible_effect)
}
fn ensure_deadline(deadline: Instant, possible_effect: bool) -> Result<(), ToolError> {
    if Instant::now() >= deadline {
        return Err(if possible_effect {
            uncertain("Input deadline exceeded after possible effect; do not replay")
        } else {
            ToolError::new(
                "deadline_exceeded",
                "Input deadline exceeded before dispatch",
            )
        });
    }
    Ok(())
}
fn ack(operation: &str, id: &str, backend: &str) -> ToolOutput {
    ToolOutput::json(
        json!({"operation":operation, "window_id":id, "backend":backend,
        "state":"APPLIED_UNVERIFIED", "verification":"Input dispatched; inspect application effect before retrying"}),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: i64,
    y: i64,
    w: i64,
    h: i64,
}
fn rect(w: &Value) -> Result<Rect, ToolError> {
    let pair = |k: &str| -> Result<(i64, i64), ToolError> {
        Ok((
            w[k][0]
                .as_i64()
                .ok_or_else(|| stale("Window geometry unavailable"))?,
            w[k][1]
                .as_i64()
                .ok_or_else(|| stale("Window geometry unavailable"))?,
        ))
    };
    let (x, y) = pair("at")?;
    let (w, h) = pair("size")?;
    if !(1..=32768).contains(&w)
        || !(1..=32768).contains(&h)
        || x.abs_diff(0) > 32768
        || y.abs_diff(0) > 32768
    {
        return Err(stale("Window geometry out of bounds"));
    }
    Ok(Rect { x, y, w, h })
}
fn inside(r: Rect, x: i64, y: i64) -> bool {
    x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h
}
fn global_point(r: Rect, p: Point, width: u32, height: u32) -> Result<(u32, u32), ToolError> {
    if p.x < 0 || p.y < 0 || p.x >= r.w || p.y >= r.h {
        return Err(invalid("Point outside target window"));
    }
    let x = r.x + p.x;
    let y = r.y + p.y;
    if x < 0 || y < 0 || x >= i64::from(width) || y >= i64::from(height) {
        return Err(invalid("Point outside output"));
    }
    Ok((x as u32, y as u32))
}
fn monitor_resolution(mons: &Value) -> Result<(u32, u32), ToolError> {
    let monitors = mons
        .as_array()
        .ok_or_else(|| stale("Monitor metadata unavailable"))?;
    if monitors.len() != 1 {
        return Err(unsupported("Pointer supports one output only"));
    }
    let m = &monitors[0];
    if m["transform"].as_i64() != Some(0)
        || m["x"].as_i64() != Some(0)
        || m["y"].as_i64() != Some(0)
        || m["scale"].as_f64() != Some(1.0)
    {
        return Err(unsupported(
            "Pointer requires unrotated origin-zero output at scale 1",
        ));
    }
    let dimension = |k: &str| {
        m[k].as_u64()
            .filter(|n| (1..=32768).contains(n))
            .map(|n| n as u32)
            .ok_or_else(|| stale("Invalid monitor dimension"))
    };
    Ok((dimension("width")?, dimension("height")?))
}
fn visible_native(w: &Value) -> Result<(), ToolError> {
    if w["mapped"].as_bool() != Some(true)
        || w["hidden"].as_bool() == Some(true)
        || w["visible"].as_bool() == Some(false)
        || w["acceptsInput"].as_bool() == Some(false)
    {
        return Err(stale("Target is not a visible input surface"));
    }
    if w["xwayland"].as_bool() != Some(false) {
        return Err(unsupported(
            "Native input does not support XWayland targets in this release",
        ));
    }
    Ok(())
}

// Top/overlay layer-shell surfaces stack above ordinary toplevels.
// Background and bottom layers are behind them; popups not in this inventory
// remain an explicit compositor limitation (never mark a click verified).
fn reject_layer_overlap(layers: &Value, output: &str, x: i64, y: i64) -> Result<(), ToolError> {
    let levels = layers[output]["levels"]
        .as_object()
        .ok_or_else(|| stale("Layer-shell inventory unavailable"))?;
    for level in ["2", "3"] {
        let surfaces = levels
            .get(level)
            .and_then(Value::as_array)
            .ok_or_else(|| stale("Layer-shell level unavailable"))?;
        for surface in surfaces {
            let val = |k: &str| {
                surface[k]
                    .as_i64()
                    .filter(|v| v.abs_diff(0) <= 32768)
                    .ok_or_else(|| stale("Layer-shell geometry unavailable"))
            };
            let r = Rect {
                x: val("x")?,
                y: val("y")?,
                w: val("w")?,
                h: val("h")?,
            };
            if r.w < 0 || r.h < 0 {
                return Err(stale("Layer-shell geometry invalid"));
            }
            if inside(r, x, y) {
                return Err(stale(
                    "Top or overlay layer-shell surface overlaps intended point",
                ));
            }
        }
    }
    Ok(())
}

async fn check_point(
    id: &str,
    snapshot: &str,
    p: Point,
    expected: Option<Rect>,
) -> Result<(Rect, u32, u32, u32, u32), ToolError> {
    let w = desktop::active_target(id).await?;
    visible_native(&w)?;
    desktop::validate_snapshot(snapshot, &w).await?;
    desktop::validate_point(snapshot, &w, p.x, p.y).await?;
    let r = rect(&w)?;
    if expected.is_some_and(|v| v != r) {
        return Err(stale("Target geometry changed"));
    }
    let monitors = desktop::query("monitors").await?;
    let (width, height) = monitor_resolution(&monitors)?;
    let (x, y) = global_point(r, p, width, height)?;
    let output = monitors[0]["name"]
        .as_str()
        .ok_or_else(|| stale("Output name unavailable"))?;
    reject_layer_overlap(
        &desktop::query("layers").await?,
        output,
        i64::from(x),
        i64::from(y),
    )?;
    let clients = desktop::query("clients").await?;
    let list = clients
        .as_array()
        .ok_or_else(|| stale("Window inventory unavailable"))?;
    for other in list {
        if other["address"] == w["address"]
            || other["mapped"].as_bool() != Some(true)
            || other["hidden"].as_bool() == Some(true)
            || other["visible"].as_bool() == Some(false)
        {
            continue;
        }
        if other["workspace"]["id"] != w["workspace"]["id"]
            && other["pinned"].as_bool() != Some(true)
        {
            continue;
        }
        // Fail closed even when an overlapping client might be below the target.
        if inside(rect(other)?, i64::from(x), i64::from(y)) {
            return Err(stale("Another mapped window overlaps the intended point"));
        }
    }
    // Do not assume the task lock excludes the human.
    let latest = desktop::active_target(id).await?;
    if rect(&latest)? != r || latest["workspace"]["id"] != w["workspace"]["id"] {
        return Err(stale("Target changed during validation"));
    }
    Ok((r, x, y, width, height))
}

async fn open_pointer() -> Result<pointer::Pointer, ToolError> {
    // Initial registry setup is read-only. If it times out, the worker cannot send input.
    // Blocking Wayland discovery may hang if a compositor stops responding.
    // Retain a single permit inside the blocking worker, not the waiting future.
    // A timed-out worker cannot accumulate additional workers or dispatch input.
    static DISCOVERY: std::sync::LazyLock<std::sync::Arc<tokio::sync::Semaphore>> =
        std::sync::LazyLock::new(|| std::sync::Arc::new(tokio::sync::Semaphore::new(1)));
    let permit = DISCOVERY
        .clone()
        .try_acquire_owned()
        .map_err(|_| ToolError::new("busy", "Existing Wayland registry discovery still running"))?;
    timeout(
        Duration::from_secs(2),
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            pointer::Pointer::connect()
        }),
    )
    .await
    .map_err(|_| ToolError::new("deadline_exceeded", "Wayland registry discovery timed out"))?
    .map_err(|_| ToolError::new("backend_failed", "Pointer initialization failed"))?
}

async fn move_checked(
    ptr: &pointer::Pointer,
    id: &str,
    snapshot: &str,
    p: Point,
    expected: Option<Rect>,
) -> Result<Rect, ToolError> {
    ensure_not_cancelled(false)?;
    let (r, x, y, width, height) = check_point(id, snapshot, p, expected).await?;
    ensure_not_cancelled(false)?;
    ptr.move_to(x, y, width, height)?;
    sleep(Duration::from_millis(30)).await;
    ensure_not_cancelled(true)?;
    let current = check_point(id, snapshot, p, Some(r))
        .await
        .map_err(|_| uncertain("Focus or target geometry changed after pointer move"))?;
    let cursor = desktop::query("cursorpos")
        .await
        .map_err(|_| uncertain("Pointer move sent; cursor position not verified"))?;
    let (cx, cy) = (cursor["x"].as_f64(), cursor["y"].as_f64());
    if !matches!((cx,cy),(Some(cx),Some(cy)) if (cx-f64::from(current.1)).abs()<=2.0 && (cy-f64::from(current.2)).abs()<=2.0)
    {
        return Err(uncertain("Pointer move sent but observed cursor differs"));
    }
    ensure_not_cancelled(true)?;
    Ok(r)
}

async fn verify_before_button(
    id: &str,
    snapshot: &str,
    p: Point,
    r: Rect,
) -> Result<(), ToolError> {
    ensure_not_cancelled(true)?;
    let (_, x, y, _, _) = check_point(id, snapshot, p, Some(r))
        .await
        .map_err(|_| uncertain("Pointer moved but target changed before button event"))?;
    let cursor = desktop::query("cursorpos")
        .await
        .map_err(|_| uncertain("Cursor state unavailable"))?;
    if !matches!((cursor["x"].as_f64(),cursor["y"].as_f64()),(Some(cx),Some(cy)) if (cx-f64::from(x)).abs()<=2.0 && (cy-f64::from(y)).abs()<=2.0)
    {
        return Err(uncertain("Cursor changed before action"));
    }
    let w = desktop::active_target(id)
        .await
        .map_err(|_| uncertain("Target focus changed before action"))?;
    if rect(&w).map_err(|_| uncertain("Target geometry unavailable before action"))? != r {
        return Err(uncertain("Target geometry changed before action"));
    }
    ensure_not_cancelled(true)?;
    Ok(())
}

fn validate_scroll(axis: &Axis, amount: i32) -> Result<(), ToolError> {
    // Horizontal compositor protocol delivery was observed but the GTK target
    // effect could not be verified with wheel, continuous or finger sources.
    // Refuse before creating a device, moving the pointer or emitting events.
    if matches!(axis, Axis::Horizontal) {
        return Err(unsupported(
            "Horizontal scroll application effect is not verified",
        ));
    }
    if amount == 0 || !(-10..=10).contains(&amount) {
        return Err(invalid("Scroll amount must be nonzero and within ±10"));
    }
    Ok(())
}
fn validate_text(s: &str) -> Result<(), ToolError> {
    if s.is_empty() || s.len() > 4096 || s.chars().any(char::is_control) {
        return Err(invalid(
            "Text must be printable single-line, 1–4096 UTF-8 bytes",
        ));
    }
    Ok(())
}
fn key_allowed(k: &str) -> bool {
    (k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric())
        || matches!(
            k,
            "space"
                | "Return"
                | "Tab"
                | "Escape"
                | "BackSpace"
                | "Delete"
                | "Left"
                | "Right"
                | "Up"
                | "Down"
                | "Home"
                | "End"
                | "Page_Up"
                | "Page_Down"
                | "Insert"
                | "KP_Enter"
                | "F1"
                | "F2"
                | "F3"
                | "F4"
                | "F5"
                | "F6"
                | "F7"
                | "F8"
                | "F9"
                | "F10"
                | "F11"
                | "F12"
        )
}
fn validate_key(a: &KeyArgs) -> Result<(), ToolError> {
    if !key_allowed(&a.key) {
        return Err(invalid("Unsupported key name"));
    }
    for (i, m) in a.modifiers.iter().enumerate() {
        if a.modifiers[..i].contains(m) {
            return Err(invalid("Duplicate modifier"));
        }
    }
    // Explicit confirmation for shortcuts beyond plain text/navigation.
    if (!a.modifiers.iter().all(|m| *m == Modifier::Shift)
        || matches!(
            a.key.as_str(),
            "Return"
                | "KP_Enter"
                | "Delete"
                | "Insert"
                | "F1"
                | "F2"
                | "F3"
                | "F4"
                | "F5"
                | "F6"
                | "F7"
                | "F8"
                | "F9"
                | "F10"
                | "F11"
                | "F12"
        ))
        && !a.allow_submit
    {
        return Err(ToolError::new(
            "permission_denied",
            "Action requires explicit allow_submit",
        ));
    }
    Ok(())
}
async fn wtype(id: &str, args: &[String], text: Option<&str>) -> Result<(), ToolError> {
    ensure_not_cancelled(false)?;
    let w = desktop::active_target(id).await?;
    visible_native(&w)?;
    crate::accessibility::require_nonsensitive_focus(id).await?;
    desktop::active_target(id).await?;
    let mut cmd = Command::new("wtype");
    cmd.args(args)
        .kill_on_drop(true)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    cmd.stdin(if text.is_some() {
        std::process::Stdio::piped()
    } else {
        std::process::Stdio::null()
    });
    ensure_not_cancelled(false)?;
    // Once spawned, do not interrupt midway through a modifier/key sequence.
    // Cancellation remains request-only until bounded process completion.
    let mut child = cmd
        .spawn()
        .map_err(|_| unsupported("wtype virtual keyboard helper unavailable"))?;
    let result = timeout(Duration::from_secs(3), async {
        if let Some(s) = text {
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| uncertain("Input stream unavailable"))?;
            stdin
                .write_all(s.as_bytes())
                .await
                .map_err(|_| uncertain("Text may have been partially delivered"))?;
            stdin
                .shutdown()
                .await
                .map_err(|_| uncertain("Text stream may have been partially delivered"))?;
        }
        child
            .wait()
            .await
            .map_err(|_| uncertain("Keyboard helper status unavailable"))
    })
    .await
    .map_err(|_| uncertain("Keyboard timeout; do not replay"))??;
    if !result.success() {
        return Err(uncertain(
            "Keyboard helper failed after start; do not replay",
        ));
    }
    desktop::active_target(id)
        .await
        .map_err(|_| uncertain("Focus changed after keyboard dispatch"))?;
    ensure_not_cancelled(true)?;
    Ok(())
}

async fn background_keymap() -> Result<String, ToolError> {
    let devices = desktop::query("devices").await?;
    let keys = devices["keyboards"]
        .as_array()
        .ok_or_else(|| unsupported("Keyboard layout unavailable"))?;
    let mut layouts = keys
        .iter()
        .filter(|k| k["main"].as_bool() == Some(true))
        .filter_map(|k| k["active_keymap"].as_str());
    let layout = layouts
        .next()
        .ok_or_else(|| unsupported("Main keyboard layout unavailable"))?;
    if layouts.next().is_some() || !matches!(layout, "Portuguese (Brazil)" | "English (US)") {
        return Err(unsupported("Background keymap not supported"));
    }
    Ok(layout.to_owned())
}
fn ascii_key(c: char, layout: &str) -> Option<(String, &'static str)> {
    // Only layout-independent unshifted ASCII is admitted on the locally tested Brazilian map.
    if c.is_ascii_lowercase() || c.is_ascii_digit() {
        return Some((c.to_string(), ""));
    }
    if c == ' ' {
        return Some(("space".into(), ""));
    }
    if c.is_ascii_uppercase() {
        return Some((c.to_ascii_lowercase().to_string(), "SHIFT"));
    }
    if layout != "English (US)" {
        return None;
    }
    let (key, mods) = match c {
        '-' => ("minus", ""),
        '_' => ("minus", "SHIFT"),
        '=' => ("equal", ""),
        '+' => ("equal", "SHIFT"),
        '[' => ("bracketleft", ""),
        '{' => ("bracketleft", "SHIFT"),
        ']' => ("bracketright", ""),
        '}' => ("bracketright", "SHIFT"),
        '\\' => ("backslash", ""),
        '|' => ("backslash", "SHIFT"),
        ';' => ("semicolon", ""),
        ':' => ("semicolon", "SHIFT"),
        '\'' => ("apostrophe", ""),
        '"' => ("apostrophe", "SHIFT"),
        ',' => ("comma", ""),
        '<' => ("comma", "SHIFT"),
        '.' => ("period", ""),
        '>' => ("period", "SHIFT"),
        '/' => ("slash", ""),
        '?' => ("slash", "SHIFT"),
        '`' => ("grave", ""),
        '~' => ("grave", "SHIFT"),
        '!' => ("1", "SHIFT"),
        '@' => ("2", "SHIFT"),
        '#' => ("3", "SHIFT"),
        '$' => ("4", "SHIFT"),
        '%' => ("5", "SHIFT"),
        '^' => ("6", "SHIFT"),
        '&' => ("7", "SHIFT"),
        '*' => ("8", "SHIFT"),
        '(' => ("9", "SHIFT"),
        ')' => ("0", "SHIFT"),
        _ => return None,
    };
    Some((key.to_owned(), mods))
}
fn hyprland_socket() -> Result<std::path::PathBuf, ToolError> {
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
        .map_err(|_| unsupported("Hyprland session socket unavailable"))?;
    if sig.is_empty()
        || sig.len() > 256
        || !sig
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err(unsupported("Invalid compositor session signature"));
    }
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| unsupported("Hyprland runtime directory unavailable"))?;
    Ok(std::path::PathBuf::from(runtime)
        .join("hypr")
        .join(sig)
        .join(".socket.sock"))
}

fn key_expr(selector: &str, key: &str, mods: &str, state: &str) -> String {
    format!(
        "hl.dsp.send_key_state({{window=\"{selector}\",mods=\"{mods}\",key=\"{key}\",state=\"{state}\"}})"
    )
}

// Release only after an uncertain down/up batch, including cancellation.
// Never repeats the down event. The original session ID and stable selector must still resolve.
struct ReleaseGuard {
    window_id: String,
    selector: String,
    key: String,
    mods: String,
    armed: bool,
}
impl ReleaseGuard {
    async fn release_only(&self) -> bool {
        release_only(&self.window_id, &self.selector, &self.key, &self.mods).await
    }
}
async fn release_only(id: &str, selector: &str, key: &str, mods: &str) -> bool {
    if desktop::require_unlocked().await.is_err() {
        return false;
    }
    let Ok(window) = desktop::resolve_window(id).await else {
        return false;
    };
    if desktop::stable_selector(&window).ok().as_deref() != Some(selector) {
        return false;
    }
    let Ok(path) = hyprland_socket() else {
        return false;
    };
    let Ok(Ok(stream)) = timeout(
        Duration::from_secs(1),
        tokio::net::UnixStream::connect(path),
    )
    .await
    else {
        return false;
    };
    let message = format!("dispatch {}", key_expr(selector, key, mods, "up"));
    matches!(send_ipc(stream,&message).await, Ok(response) if response.as_slice()==b"ok")
}
impl Drop for ReleaseGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        // Only an interrupted runtime/future reaches Drop armed. Normal errors await
        // release_only under the caller's operation lock; shutdown cleanup is best effort.
        let (id, selector, key, mods) = (
            self.window_id.clone(),
            self.selector.clone(),
            self.key.clone(),
            self.mods.clone(),
        );
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = release_only(&id, &selector, &key, &mods).await;
            });
        }
    }
}

async fn send_ipc(mut stream: tokio::net::UnixStream, command: &str) -> Result<Vec<u8>, ToolError> {
    timeout(Duration::from_secs(2), async {
        stream.write_all(command.as_bytes()).await?;
        stream.shutdown().await?;
        let mut response = Vec::new();
        (&mut stream).take(1025).read_to_end(&mut response).await?;
        Ok::<_, std::io::Error>(response)
    })
    .await
    .map_err(|_| uncertain("Background key batch timed out; do not replay"))?
    .map_err(|_| uncertain("Background key batch I/O failed; do not replay"))
}
async fn directed_key(id: &str, key: &str, mods: &str, deadline: Instant) -> Result<(), ToolError> {
    ensure_not_cancelled(false)?;
    ensure_deadline(deadline, false)?;
    desktop::require_unlocked().await?;
    // Never reuse the accessibility validation across keys: an event handler may
    // navigate to a different field, including a sensitive control.
    crate::accessibility::require_nonsensitive_focus(id).await?;
    ensure_not_cancelled(false)?;
    ensure_deadline(deadline, false)?;
    let w = desktop::resolve_window(id).await?;
    if w["mapped"].as_bool() != Some(true) || w["xwayland"].as_bool() != Some(false) {
        return Err(stale("Background target unavailable"));
    }
    let selector = desktop::stable_selector(&w)?;
    let command = format!(
        "[[BATCH]]dispatch {};dispatch {}",
        key_expr(&selector, key, mods, "down"),
        key_expr(&selector, key, mods, "up")
    );
    let path = hyprland_socket()?;
    let stream = timeout(
        Duration::from_secs(1),
        tokio::net::UnixStream::connect(path),
    )
    .await
    .map_err(|_| ToolError::new("deadline_exceeded", "Hyprland connection timeout"))?
    .map_err(|_| unsupported("Hyprland socket unavailable"))?;
    ensure_not_cancelled(false)?;
    ensure_deadline(deadline, false)?;
    let mut guard = ReleaseGuard {
        window_id: id.to_owned(),
        selector,
        key: key.to_owned(),
        mods: mods.to_owned(),
        armed: true,
    };
    let response = send_ipc(stream, &command).await;
    let confirmed = response.as_ref().is_ok_and(|response| {
        std::str::from_utf8(response)
            .ok()
            .is_some_and(|reply| reply.split_whitespace().eq(["ok", "ok"]))
    });
    if !confirmed {
        let released = guard.release_only().await;
        guard.armed = false;
        return Err(uncertain(if released {
            "Background key batch not confirmed; release acknowledged; do not replay"
        } else {
            "Background key batch not confirmed; release not verified; do not replay"
        }));
    }
    guard.armed = false;
    ensure_not_cancelled(true)?;
    Ok(())
}

fn normalize_optional_nulls(args: &mut Value) {
    if let Some(obj) = args.as_object_mut() {
        for key in ["button", "count", "delivery", "modifiers", "allow_submit"] {
            if obj.get(key).is_some_and(Value::is_null) {
                obj.remove(key);
            }
        }
    }
}

pub async fn call(name: &str, mut args: Value) -> Result<ToolOutput, ToolError> {
    normalize_optional_nulls(&mut args);
    ensure_not_cancelled(false)?;
    match name {
        "move_pointer" => {
            let a: MoveArgs = parse(args)?;
            check_point(&a.window_id, &a.snapshot_id, a.point, None).await?;
            let ptr = open_pointer().await?;
            move_checked(&ptr, &a.window_id, &a.snapshot_id, a.point, None).await?;
            Ok(ToolOutput::json(
                json!({"operation":name,"window_id":a.window_id,"backend":"wayland_virtual_pointer","state":"APPLIED_VERIFIED","verification":"Cursor observed at requested coordinate"}),
            ))
        }
        "click" => {
            let a: ClickArgs = parse(args)?;
            if !(1..=2).contains(&a.count) {
                return Err(invalid("Click count must be 1 or 2"));
            }
            check_point(&a.window_id, &a.snapshot_id, a.point, None).await?;
            let mut ptr = open_pointer().await?;
            let r = move_checked(&ptr, &a.window_id, &a.snapshot_id, a.point, None).await?;
            for _ in 0..a.count {
                verify_before_button(&a.window_id, &a.snapshot_id, a.point, r).await?;
                ensure_not_cancelled(true)?;
                ptr.press(a.button.code())?;
                // Release always runs, even when cancellation arrived after press.
                ptr.release()?;
                ensure_not_cancelled(true)?;
            }
            Ok(ack(name, &a.window_id, "wayland_virtual_pointer"))
        }
        "drag" => {
            let a: DragArgs = parse(args)?;
            if !(2..=64).contains(&a.points.len()) || !(10..=1200).contains(&a.duration_ms) {
                return Err(invalid("Drag requires 2–64 points and duration 10–1200 ms"));
            }
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut baseline = None;
            for p in &a.points {
                ensure_not_cancelled(false)?;
                let (r, ..) = timeout(
                    deadline.saturating_duration_since(Instant::now()),
                    check_point(&a.window_id, &a.snapshot_id, *p, baseline),
                )
                .await
                .map_err(|_| {
                    ToolError::new(
                        "deadline_exceeded",
                        "Drag validation exceeded internal deadline",
                    )
                })??;
                baseline = Some(r);
            }
            ensure_deadline(deadline, false)?;
            let mut ptr = open_pointer().await?;
            ensure_deadline(deadline, false)?;
            let r = move_checked(&ptr, &a.window_id, &a.snapshot_id, a.points[0], baseline).await?;
            ensure_deadline(deadline, true)?;
            verify_before_button(&a.window_id, &a.snapshot_id, a.points[0], r).await?;
            ensure_deadline(deadline, true)?;
            ensure_not_cancelled(true)?;
            ptr.press(a.button.code())?;
            let delay =
                Duration::from_millis(u64::from(a.duration_ms) / (a.points.len() as u64 - 1));
            for p in &a.points[1..] {
                sleep(delay).await;
                if let Err(e) = ensure_not_cancelled(true) {
                    let _ = ptr.release();
                    return Err(e);
                }
                if !matches!(
                    timeout(
                        deadline.saturating_duration_since(Instant::now()),
                        move_checked(&ptr, &a.window_id, &a.snapshot_id, *p, Some(r))
                    )
                    .await,
                    Ok(Ok(_))
                ) {
                    let _ = ptr.release();
                    return Err(uncertain(
                        "Drag partially dispatched; button release attempted",
                    ));
                }
            }
            ptr.release()?;
            ensure_not_cancelled(true)?;
            Ok(ack(name, &a.window_id, "wayland_virtual_pointer"))
        }
        "scroll" => {
            let a: ScrollArgs = parse(args)?;
            validate_scroll(&a.axis, a.amount)?;
            check_point(&a.window_id, &a.snapshot_id, a.point, None).await?;
            let move_ptr = open_pointer().await?;
            let r = move_checked(&move_ptr, &a.window_id, &a.snapshot_id, a.point, None).await?;
            // The previously validated C backend uses a fresh wheel device after
            // disposing the absolute-motion device. Preserve that lifecycle here.
            drop(move_ptr);
            ensure_not_cancelled(true)?;
            let wheel = open_pointer().await.map_err(|_| {
                uncertain("Cursor moved but wheel device unavailable; inspect before retrying")
            })?;
            verify_before_button(&a.window_id, &a.snapshot_id, a.point, r).await?;
            ensure_not_cancelled(true)?;
            wheel.scroll_vertical(a.amount)?;
            ensure_not_cancelled(true)?;
            Ok(ack(name, &a.window_id, "wayland_virtual_pointer"))
        }
        "type_text" => {
            let a: TextArgs = parse(args)?;
            validate_text(&a.text)?;
            match a.delivery {
                Delivery::Foreground => {
                    wtype(&a.window_id, &["-".to_owned()], Some(&a.text)).await?;
                    Ok(ToolOutput::json(
                        json!({"operation":name,"window_id":a.window_id,
                        "backend":"wtype_stdin_virtual_keyboard","state":"APPLIED_UNVERIFIED",
                        "verification":"Shared keyboard dispatch; focus checked before/after, not continuously; cancellation during helper execution is request-only. Prefer set_element_text for exact semantic targets; inspect effect before retrying"}),
                    ))
                }
                Delivery::Background => {
                    if a.text.len() > 64 {
                        return Err(invalid(
                            "Background text limited to 64 ASCII bytes per call",
                        ));
                    }
                    let layout = background_keymap().await?;
                    let keys = a
                        .text
                        .chars()
                        .map(|c| {
                            ascii_key(c, &layout).ok_or_else(|| {
                                unsupported("Character not supported by current background keymap")
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let deadline = Instant::now() + Duration::from_secs(10);
                    for (i, (key, mods)) in keys.into_iter().enumerate() {
                        ensure_not_cancelled(i != 0)?;
                        ensure_deadline(deadline, i != 0)?;
                        // Validate keymap and sensitive focus again before each dispatch.
                        let result = async {
                            if background_keymap().await? != layout {
                                return Err(stale("Background keymap changed"));
                            }
                            directed_key(&a.window_id, &key, mods, deadline).await
                        }
                        .await;
                        if let Err(e) = result {
                            return Err(if i == 0 {
                                e
                            } else {
                                uncertain(
                                    "Background text stopped after earlier dispatch; do not replay",
                                )
                            });
                        }
                    }
                    Ok(ack(name, &a.window_id, "hyprland_send_key_state"))
                }
            }
        }
        "press_key" => {
            let a: KeyArgs = parse(args)?;
            validate_key(&a)?;
            match a.delivery {
                Delivery::Foreground => {
                    let mut v = Vec::new();
                    for m in &a.modifiers {
                        v.extend(["-M".to_owned(), m.wtype().to_owned()]);
                    }
                    v.extend(["-k".to_owned(), a.key.clone()]);
                    for m in a.modifiers.iter().rev() {
                        v.extend(["-m".to_owned(), m.wtype().to_owned()]);
                    }
                    wtype(&a.window_id, &v, None).await?;
                    Ok(ack(name, &a.window_id, "wtype_virtual_keyboard"))
                }
                Delivery::Background => {
                    if !a.modifiers.is_empty() {
                        return Err(unsupported("Background key chords not supported"));
                    }
                    let layout = background_keymap().await?;
                    let (key, mods) = if a.key == "space" {
                        ("space".to_owned(), "")
                    } else if a.key.len() == 1 {
                        ascii_key(a.key.chars().next().unwrap_or('\0'), &layout)
                            .ok_or_else(|| unsupported("Background key unsupported"))?
                    } else {
                        return Err(unsupported(
                            "Background key unsupported; only alphanumeric ASCII and space",
                        ));
                    };
                    directed_key(
                        &a.window_id,
                        &key,
                        mods,
                        Instant::now() + Duration::from_secs(10),
                    )
                    .await?;
                    Ok(ack(name, &a.window_id, "hyprland_send_key_state"))
                }
            }
        }
        _ => Err(invalid("Unknown input operation")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn points_are_window_relative_and_bounded() {
        let r = Rect {
            x: 100,
            y: 20,
            w: 200,
            h: 150,
        };
        assert_eq!(
            global_point(r, Point { x: 0, y: 0 }, 500, 500).unwrap(),
            (100, 20)
        );
        assert!(global_point(r, Point { x: 200, y: 1 }, 500, 500).is_err());
        assert!(global_point(r, Point { x: -1, y: 0 }, 500, 500).is_err());
        assert!(global_point(r, Point { x: 0, y: 0 }, 100, 500).is_err());
    }
    #[test]
    fn unsafe_text_and_background_keys_are_rejected() {
        assert!(validate_text("abc\n").is_err());
        assert!(validate_text("á").is_ok());
        assert!(ascii_key('é', "Portuguese (Brazil)").is_none());
        assert!(ascii_key('@', "Portuguese (Brazil)").is_none());
        assert_eq!(
            ascii_key('@', "English (US)").unwrap(),
            ("2".into(), "SHIFT")
        );
    }
    #[test]
    fn input_key_requires_explicit_confirmation() {
        let mut a = KeyArgs {
            window_id: "x".into(),
            key: "Return".into(),
            modifiers: vec![],
            delivery: Delivery::Foreground,
            allow_submit: false,
        };
        assert!(validate_key(&a).is_err());
        a.allow_submit = true;
        assert!(validate_key(&a).is_ok());
        a.key = "fake; exec".into();
        assert!(validate_key(&a).is_err());
        a.key = "a".into();
        a.modifiers = vec![Modifier::Ctrl, Modifier::Ctrl];
        assert!(validate_key(&a).is_err());
    }
    #[test]
    fn optional_null_matches_default() {
        let mut v =
            json!({"window_id":"x","key":"a","delivery":null,"allow_submit":null,"modifiers":null});
        normalize_optional_nulls(&mut v);
        let a: KeyArgs = parse(v).unwrap();
        assert_eq!(a.delivery, Delivery::Foreground);
        assert!(a.modifiers.is_empty() && !a.allow_submit);
        let mut c = json!({"window_id":"x","snapshot_id":"s","point":{"x":1,"y":1},"button":null,"count":null});
        normalize_optional_nulls(&mut c);
        assert_eq!(parse::<ClickArgs>(c).unwrap().count, 1);
    }
    #[test]
    fn scroll_preflight_rejects_unverified_horizontal_and_bad_amounts() {
        assert_eq!(
            validate_scroll(&Axis::Horizontal, 1).unwrap_err().code,
            "unsupported"
        );
        assert!(validate_scroll(&Axis::Vertical, 1).is_ok());
        assert!(validate_scroll(&Axis::Vertical, -10).is_ok());
        assert!(validate_scroll(&Axis::Vertical, 0).is_err());
        assert!(validate_scroll(&Axis::Vertical, 11).is_err());
    }
    #[test]
    fn cancellation_distinguishes_no_effect_and_uncertain() {
        assert!(cancellation_status(false, true).is_ok());
        assert_eq!(
            cancellation_status(true, false).unwrap_err().code,
            "cancelled"
        );
        assert_eq!(
            cancellation_status(true, true).unwrap_err().code,
            "uncertain_effect"
        );
    }
    #[test]
    fn deadline_distinguishes_no_effect_and_uncertain() {
        let expired = Instant::now();
        assert_eq!(
            ensure_deadline(expired, false).unwrap_err().code,
            "deadline_exceeded"
        );
        assert_eq!(
            ensure_deadline(expired, true).unwrap_err().code,
            "uncertain_effect"
        );
        assert!(ensure_deadline(Instant::now() + Duration::from_secs(1), false).is_ok());
    }
    #[test]
    fn layer_shell_overlay_rejected() {
        let layers = json!({"eDP-1":{"levels":{"0":[{"x":0,"y":0,"w":1920,"h":1080}],"1":[],"2":[{"x":0,"y":0,"w":1920,"h":27}],"3":[]}}});
        assert!(reject_layer_overlap(&layers, "eDP-1", 5, 15).is_err());
        assert!(reject_layer_overlap(&layers, "eDP-1", 5, 28).is_ok());
        assert!(reject_layer_overlap(&layers, "wrong", 5, 28).is_err());
    }
    #[test]
    fn monitor_failure_closed() {
        assert!(
            monitor_resolution(
                &json!([{"width":1920,"height":1080,"scale":1,"transform":0,"x":0,"y":0}])
            )
            .is_ok()
        );
        assert!(
            monitor_resolution(
                &json!([{"width":1920,"height":1080,"scale":1.25,"transform":0,"x":0,"y":0}])
            )
            .is_err()
        );
        assert!(monitor_resolution(&json!([])).is_err());
    }
}
