//! Hyprland inventory, window operations, capture and local catalogs.
mod capture;
mod catalog;

use crate::{ToolError, ToolOutput};
use serde_json::{Value, json};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    process::Stdio,
    sync::OnceLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

pub use capture::{validate_point, validate_snapshot};

pub(super) fn err(code: &str, msg: &str) -> ToolError {
    ToolError::new(code, msg)
}

const JSON_CAP: usize = 2 * 1024 * 1024;

pub(super) async fn command(
    bin: &str,
    args: &[&str],
    max: usize,
    seconds: u64,
) -> Result<Vec<u8>, ToolError> {
    let mut child = Command::new(bin)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| err("unsupported", "Required local backend unavailable"))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| err("backend_failed", "Backend pipe unavailable"))?;
    timeout(Duration::from_secs(seconds), async {
        let mut bytes = Vec::new();
        (&mut stdout)
            .take(max as u64 + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| err("backend_failed", "Backend read failed"))?;
        if bytes.len() > max {
            return Err(err(
                "backend_failed",
                "Backend output exceeded bounded limit",
            ));
        }
        let status = child
            .wait()
            .await
            .map_err(|_| err("backend_failed", "Backend wait failed"))?;
        if !status.success() {
            return Err(err(
                "backend_failed",
                "Local backend did not complete successfully",
            ));
        }
        Ok(bytes)
    })
    .await
    .map_err(|_| err("deadline_exceeded", "Local backend deadline exceeded"))?
}

fn session_binding() -> Result<(), ToolError> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let uid = unsafe { libc::geteuid() };
    let runtime = std::env::var("XDG_RUNTIME_DIR")
        .map_err(|_| err("permission_denied", "Runtime unavailable"))?;
    if runtime != format!("/run/user/{uid}") {
        return Err(err(
            "permission_denied",
            "Runtime does not belong to current UID",
        ));
    }
    let safe_env = |name| {
        std::env::var(name)
            .ok()
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 160
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            })
            .ok_or_else(|| err("permission_denied", "Unsafe or missing compositor identity"))
    };
    let signature = safe_env("HYPRLAND_INSTANCE_SIGNATURE")?;
    let display = safe_env("WAYLAND_DISPLAY")?;
    let paths = [
        runtime.clone(),
        format!("{runtime}/hypr"),
        format!("{runtime}/hypr/{signature}"),
        format!("{runtime}/hypr/{signature}/.socket.sock"),
        format!("{runtime}/{display}"),
    ];
    let mut identities = Vec::new();
    for (index, path) in paths.iter().enumerate() {
        let md = std::fs::symlink_metadata(path)
            .map_err(|_| err("permission_denied", "Session socket unavailable"))?;
        if md.uid() != uid
            || if index < 3 {
                !md.is_dir()
            } else {
                !md.file_type().is_socket()
            }
        {
            return Err(err(
                "permission_denied",
                "Session socket owner/type mismatch",
            ));
        }
        identities.push((path.clone(), md.dev(), md.ino()));
    }
    static BINDING: OnceLock<Vec<(String, u64, u64)>> = OnceLock::new();
    if BINDING.get_or_init(|| identities.clone()) != &identities {
        return Err(err("stale", "Compositor session changed; restart client"));
    }
    Ok(())
}

pub async fn require_unlocked() -> Result<(), ToolError> {
    session_binding()?;
    let id = std::env::var("XDG_SESSION_ID")
        .map_err(|_| err("permission_denied", "Session identity unavailable"))?;
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || id.is_empty() {
        return Err(err("permission_denied", "Invalid session identity"));
    }
    let state = command(
        "loginctl",
        &[
            "show-session",
            &id,
            "-p",
            "LockedHint",
            "-p",
            "Active",
            "-p",
            "Type",
            "-p",
            "User",
        ],
        1024,
        2,
    )
    .await?;
    let state = String::from_utf8_lossy(&state);
    if !state.lines().any(|l| l == "LockedHint=no")
        || !state.lines().any(|l| l == "Active=yes")
        || !state.lines().any(|l| l == "Type=wayland")
        || !state
            .lines()
            .any(|l| l == format!("User={}", unsafe { libc::geteuid() }))
    {
        return Err(err(
            "permission_denied",
            "Session locked, inactive, or not Wayland",
        ));
    }
    Ok(())
}

pub async fn query(name: &str) -> Result<Value, ToolError> {
    if ![
        "clients",
        "monitors",
        "workspaces",
        "activewindow",
        "activeworkspace",
        "version",
        "cursorpos",
        "devices",
        "layers",
    ]
    .contains(&name)
    {
        return Err(err("invalid_argument", "Unsupported Hyprland query"));
    }
    let bytes = command("hyprctl", &["-j", name], JSON_CAP, 3).await?;
    serde_json::from_slice(&bytes)
        .map_err(|_| err("backend_failed", "Invalid Hyprland inventory JSON"))
}

static SESSION: OnceLock<u128> = OnceLock::new();
static OBSERVED: std::sync::LazyLock<std::sync::Mutex<std::collections::VecDeque<String>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::VecDeque::new()));
fn remember_window(id: &str) {
    if let Ok(mut q) = OBSERVED.lock() {
        if let Some(i) = q.iter().position(|x| x == id) {
            q.remove(i);
        }
        while q.len() >= 4096 {
            q.pop_front();
        }
        q.push_back(id.to_owned());
    }
}
fn observed(id: &str) -> bool {
    OBSERVED.lock().is_ok_and(|q| q.iter().any(|x| x == id))
}
fn available(bin: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
}
pub(super) fn opaque_id(kind: &str, value: &Value) -> String {
    let nonce = SESSION.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    });
    let mut h = DefaultHasher::new();
    nonce.hash(&mut h);
    std::process::id().hash(&mut h);
    kind.hash(&mut h);
    value.to_string().hash(&mut h);
    format!("{kind}-{:016x}", h.finish())
}

pub fn window_id(w: &Value) -> Result<String, ToolError> {
    let addr = address(w)?;
    let stable = w["stableId"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| {
            err(
                "unsupported",
                "Compositor stable window identity unavailable",
            )
        })?;
    let pid = w["pid"]
        .as_i64()
        .filter(|n| *n > 0)
        .ok_or_else(|| err("stale", "Window process identity unavailable"))?;
    let class = w["class"]
        .as_str()
        .ok_or_else(|| err("stale", "Window class unavailable"))?;
    Ok(opaque_id("win", &json!([addr, stable, pid, class])))
}
pub fn stable_selector(w: &Value) -> Result<String, ToolError> {
    let stable = w["stableId"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| err("stale", "Invalid stable compositor identity"))?;
    Ok(format!("stableid:{stable}"))
}
pub fn address(w: &Value) -> Result<&str, ToolError> {
    w["address"]
        .as_str()
        .filter(|s| {
            s.starts_with("0x")
                && s.len() > 2
                && s.len() < 32
                && s[2..].bytes().all(|b| b.is_ascii_hexdigit())
        })
        .ok_or_else(|| err("stale", "Invalid compositor window address"))
}
fn observed_absence(list: &Value, id: &str) -> Result<bool, ToolError> {
    let mut found = false;
    for w in list
        .as_array()
        .ok_or_else(|| err("backend_failed", "Invalid inventory"))?
    {
        // An undecodable identity cannot prove absence of a particular observed window.
        let current = window_id(w).map_err(|_| {
            err(
                "uncertain_effect",
                "Inventory contains unverified window identity",
            )
        })?;
        found |= current == id;
    }
    Ok(!found)
}
pub async fn resolve_window(id: &str) -> Result<Value, ToolError> {
    if !observed(id) {
        return Err(err(
            "stale",
            "Window ID not previously returned by current inventory",
        ));
    }
    if id.len() != 20 || !id.starts_with("win-") {
        return Err(err(
            "invalid_argument",
            "Window ID must come from current inventory",
        ));
    }
    let v = query("clients").await?;
    let list = v
        .as_array()
        .ok_or_else(|| err("backend_failed", "Inventory not an array"))?;
    let mut hits = list
        .iter()
        .filter(|w| window_id(w).ok().as_deref() == Some(id));
    let w = hits
        .next()
        .ok_or_else(|| err("stale", "Window no longer resolves"))?;
    if hits.next().is_some() {
        return Err(err("ambiguous", "Window identifier collision"));
    }
    if w["mapped"].as_bool() != Some(true) {
        return Err(err("stale", "Window not mapped"));
    }
    Ok(w.clone())
}
pub async fn active_target(id: &str) -> Result<Value, ToolError> {
    require_unlocked().await?;
    let w = resolve_window(id).await?;
    let active = query("activewindow").await?;
    if window_id(&active).ok().as_deref() != Some(id)
        || w["hidden"].as_bool() != Some(false)
        || w["visible"].as_bool() != Some(true)
        || w["acceptsInput"].as_bool() != Some(true)
    {
        return Err(err(
            "stale",
            "Exact target is not visible, focused and accepting input",
        ));
    }
    Ok(w)
}
pub(super) fn check_cancel() -> Result<(), ToolError> {
    if crate::cancellation_requested() {
        return Err(err("cancelled", "Operation cancelled before effect"));
    }
    Ok(())
}
pub async fn dispatch(expr: &str) -> Result<(), ToolError> {
    require_unlocked().await?;
    check_cancel()?;
    // Internal only: expr must be generated from fixed format + validated address/numbers.
    let b = command("hyprctl", &["dispatch", expr], 8192, 3)
        .await
        .map_err(|_| {
            err(
                "uncertain_effect",
                "Dispatcher did not return a success receipt; do not retry",
            )
        })?;
    if String::from_utf8_lossy(&b).trim() != "ok" {
        return Err(err(
            "uncertain_effect",
            "Dispatcher response not successful; re-observe, do not retry",
        ));
    }
    Ok(())
}

pub(super) fn required_string<'a>(v: &'a Value, name: &str) -> Result<&'a str, ToolError> {
    v[name]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 256 && !s.contains('\0'))
        .ok_or_else(|| {
            err(
                "invalid_argument",
                "Required nonempty string missing or invalid",
            )
        })
}
pub(super) fn integer(v: &Value, name: &str, min: i64, max: i64) -> Result<i64, ToolError> {
    v[name]
        .as_i64()
        .filter(|n| *n >= min && *n <= max)
        .ok_or_else(|| err("invalid_argument", "Integer missing or out of range"))
}
fn ws(w: &Value) -> i64 {
    w["workspace"]["id"].as_i64().unwrap_or(0)
}
async fn workspace_exists(id: i64) -> Result<(), ToolError> {
    let v = query("workspaces").await?;
    if v.as_array()
        .is_some_and(|arr| arr.iter().any(|w| w["id"].as_i64() == Some(id)))
    {
        Ok(())
    } else {
        Err(err("not_found", "Workspace not in current inventory"))
    }
}
fn win_summary(w: &Value, focus_id: Option<&str>, title: bool) -> Option<Value> {
    let id = window_id(w).ok()?;
    remember_window(&id);
    let mut v = json!({"window_id":id,"app":w["class"],"workspace_id":ws(w),"monitor_id":w["monitor"],
        "at":w["at"],"size":w["size"],"mapped":w["mapped"],"visible":w["visible"],"hidden":w["hidden"],
        "floating":w["floating"],"fullscreen":w["fullscreen"],"focused":focus_id==Some(id.as_str())});
    if title {
        v["title"] = w["title"].clone();
    }
    Some(v)
}
fn receipt(target: Value, verified: bool, reason: &str) -> ToolOutput {
    ToolOutput::json(
        json!({"state":if verified{"APPLIED_VERIFIED"}else{"APPLIED_UNVERIFIED"},"backend":"hyprland-ipc","target":target,"verification":reason}),
    )
}
fn unchanged(target: Value) -> ToolOutput {
    ToolOutput::json(
        json!({"state":"NO_EFFECT","backend":"hyprland-ipc","target":target,"verification":"Requested state already observed"}),
    )
}
async fn observed_window(id: &str, predicate: impl Fn(&Value) -> bool) -> bool {
    for _ in 0..10 {
        if let Ok(w) = resolve_window(id).await
            && predicate(&w)
        {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    false
}
async fn focused(id: &str) -> bool {
    for _ in 0..10 {
        if let Ok(w) = query("activewindow").await
            && window_id(&w).ok().as_deref() == Some(id)
        {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    false
}
async fn window_action(name: &str, args: &Value) -> Result<ToolOutput, ToolError> {
    require_unlocked().await?;
    let id = required_string(args, "window_id")?;
    let w = resolve_window(id).await?;
    let target = json!({"window_id":id});
    match name {
        "focus_window" => {
            if w["acceptsInput"] != true {
                return Err(err("permission_denied", "Window does not accept input"));
            }
            if window_id(&query("activewindow").await?).ok().as_deref() == Some(id) {
                return Ok(unchanged(target));
            }
            dispatch(&format!(
                "hl.dsp.focus({{ window = \"{}\" }})",
                stable_selector(&resolve_window(id).await?)?
            ))
            .await?;
            Ok(receipt(
                target,
                focused(id).await,
                "Focus identity observed after dispatch",
            ))
        }
        "move_window" => {
            let dest = integer(args, "workspace_id", 1, i32::MAX as i64)?;
            workspace_exists(dest).await?;
            if ws(&w) == dest {
                return Ok(unchanged(target));
            }
            let selector = stable_selector(&resolve_window(id).await?)?;
            dispatch(&format!("hl.dsp.window.move({{ window = \"{selector}\", workspace = {dest}, follow = false }})")).await?;
            let verified = observed_window(id, |w| ws(w) == dest).await;
            Ok(receipt(target, verified, "Workspace membership"))
        }
        "resize_window" => {
            let dx = integer(args, "width", 100, 4096)?;
            let dy = integer(args, "height", 100, 2160)?;
            if w["size"] == json!([dx, dy]) {
                return Ok(unchanged(target));
            }
            if w["floating"] != true {
                return Err(err("unsupported", "Resize restricted to floating windows"));
            }
            let latest = resolve_window(id).await?;
            if latest["floating"] != true {
                return Err(err("stale", "Target is no longer floating"));
            }
            let selector = stable_selector(&latest)?;
            dispatch(&format!(
                "hl.dsp.window.resize({{ window = \"{selector}\", x = {dx}, y = {dy}, relative = false }})"
            ))
            .await?;
            let ok = observed_window(id, |w| w["size"] == json!([dx, dy])).await;
            Ok(receipt(target, ok, "Exact window dimensions"))
        }
        "set_window_state" => {
            let states = ["floating", "maximized", "fullscreen"]
                .into_iter()
                .filter_map(|k| args[k].as_bool().map(|v| (k, v)))
                .collect::<Vec<_>>();
            if states.len() != 1 {
                return Err(err("invalid_argument", "Exactly one state requested"));
            }
            let (key, desired) = states[0];
            let predicate = |w: &Value| match key {
                "floating" => w["floating"].as_bool() == Some(desired),
                "maximized" => w["fullscreen"].as_i64().map(|n| n & 1 != 0) == Some(desired),
                _ => w["fullscreen"].as_i64().map(|n| n & 2 != 0) == Some(desired),
            };
            if predicate(&w) {
                return Ok(unchanged(target));
            }
            let latest = resolve_window(id).await?;
            let selector = stable_selector(&latest)?;
            if predicate(&latest) {
                return Ok(unchanged(target));
            }
            let expr = if key == "floating" {
                format!(
                    "hl.dsp.window.float({{ window = \"{selector}\", action = \"{}\" }})",
                    if desired { "set" } else { "unset" }
                )
            } else {
                // Do not displace an existing fullscreen state: mode switching isn't verified.
                if desired && latest["fullscreen"].as_i64().unwrap_or(0) != 0 {
                    return Err(err("unsupported", "Clear existing fullscreen mode first"));
                }
                format!(
                    "hl.dsp.window.fullscreen({{ window = \"{selector}\", mode = \"{}\", action = \"{}\" }})",
                    if key == "maximized" {
                        "maximized"
                    } else {
                        "fullscreen"
                    },
                    if desired { "set" } else { "unset" }
                )
            };
            dispatch(&expr).await?;
            Ok(receipt(
                target,
                observed_window(id, predicate).await,
                "Window-state postcondition",
            ))
        }
        "close_window" => {
            if args["confirm"] != true {
                return Err(err(
                    "permission_denied",
                    "Explicit close confirmation required",
                ));
            }
            active_target(id).await?;
            dispatch(&format!(
                "hl.dsp.window.close({{ window = \"{}\" }})",
                stable_selector(&resolve_window(id).await?)?
            ))
            .await?;
            // Never click a subsequent modal or discard unsaved changes.
            let mut gone = false;
            for _ in 0..10 {
                if let Ok(v) = query("clients").await
                    && observed_absence(&v, id).unwrap_or(false)
                {
                    gone = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
            Ok(receipt(
                target,
                gone,
                "Window absence; confirm any app dialogs separately",
            ))
        }
        _ => Err(err("unsupported", "Unknown window operation")),
    }
}
async fn wait_for(args: &Value) -> Result<ToolOutput, ToolError> {
    require_unlocked().await?;
    let id = required_string(args, "window_id")?;
    if !observed(id) {
        return Err(err(
            "stale",
            "Cannot prove close of window not observed in this session",
        ));
    }
    let pred = required_string(args, "predicate")?;
    if !["focused", "closed", "visible", "exists"].contains(&pred) {
        return Err(err("invalid_argument", "Unsupported predicate"));
    }
    let ms = args["timeout_ms"].as_u64().unwrap_or(1000);
    if !(1..=4000).contains(&ms) {
        return Err(err("invalid_argument", "Deadline 1–4000ms"));
    }
    let result = timeout(Duration::from_millis(ms), async {
        loop {
            check_cancel()?;
            let list = query("clients").await?;
            let w = list
                .as_array()
                .ok_or_else(|| err("backend_failed", "Invalid inventory"))?
                .iter()
                .find(|w| window_id(w).ok().as_deref() == Some(id));
            let ok = match pred {
                "closed" => observed_absence(&list, id)?,
                "exists" => w.is_some(),
                "focused" => window_id(&query("activewindow").await?).ok().as_deref() == Some(id),
                _ => {
                    let active = query("activeworkspace").await?;
                    w.is_some_and(|w| {
                        w["visible"] == true
                            && w["hidden"] == false
                            && w["mapped"] == true
                            && w["workspace"]["id"] == active["id"]
                    })
                }
            };
            if ok {
                return Ok::<_, ToolError>(true);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    let matched = result.unwrap_or(Ok(false))?;
    Ok(ToolOutput::json(
        json!({"state":"NO_EFFECT","backend":"hyprland-ipc","predicate":pred,"matched":matched,"window_id":id}),
    ))
}
pub async fn capture_window_for_recording(args: Value) -> Result<ToolOutput, ToolError> {
    capture::capture("capture_window", &args, false).await
}
pub async fn call(name: &str, args: Value) -> Result<ToolOutput, ToolError> {
    match name {
        "desktop_status" => {
            let version = query("version")
                .await
                .ok()
                .and_then(|v| v["version"].as_str().map(str::to_owned));
            let unlocked = require_unlocked().await.is_ok();
            let lua_verified_version = version.as_deref().is_some_and(|v| v.starts_with("0.56."));
            Ok(ToolOutput::json(
                json!({"state":"NO_EFFECT","backend":"hyprland-ipc","compositor_version":version,
                "session_unlocked":unlocked,"capture_backend":"grim compatibility; required and checked on use",
                "capabilities":{"inventory":version.is_some()&&unlocked,"window_operations":lua_verified_version&&unlocked,"grim_available":available("grim"),"capture_available":available("grim")&&unlocked&&version.is_some(),"gio_available":available("gio"),"pacman_available":available("pacman"),"accessibility_backend":"atspi-pygobject; actual capability checked per request",
                "capture":"single unrotated unit-scale output / stableId toplevel, availability checked per call",
                "background_input":"tested ASCII dispatcher route; additional restrictions apply",
                "native_capture":false,"package_changes":false,"remote_listener":false}}),
            ))
        }
        "list_monitors" | "list_workspaces" => {
            require_unlocked().await?;
            let query_name = if name == "list_monitors" {
                "monitors"
            } else {
                "workspaces"
            };
            let items = query(query_name).await?;
            let keys: &[&str] = if name == "list_monitors" {
                &[
                    "id",
                    "name",
                    "x",
                    "y",
                    "width",
                    "height",
                    "scale",
                    "transform",
                    "focused",
                    "activeWorkspace",
                    "dpmsStatus",
                ]
            } else {
                &["id", "name", "monitor", "windows", "ispersistent"]
            };
            let active = query("activeworkspace").await?;
            let result = items
                .as_array()
                .ok_or_else(|| err("backend_failed", "Invalid inventory"))?
                .iter()
                .map(|v| {
                    let mut out = serde_json::Map::new();
                    for k in keys {
                        out.insert((*k).to_owned(), v[*k].clone());
                    }
                    if name == "list_workspaces" {
                        out.insert("active".to_owned(), json!(active["id"] == v["id"]));
                    }
                    Value::Object(out)
                })
                .collect::<Vec<_>>();
            Ok(ToolOutput::json(
                json!({"state":"NO_EFFECT","backend":"hyprland-ipc","items":result}),
            ))
        }
        "list_windows" | "active_window" => {
            require_unlocked().await?;
            let active = query("activewindow").await?;
            let f = window_id(&active).ok();
            let titles = args["include_title"] == true;
            if name == "active_window" {
                return Ok(ToolOutput::json(
                    json!({"state":"NO_EFFECT","backend":"hyprland-ipc","window":win_summary(&active,f.as_deref(), titles)}),
                ));
            }
            let work = args["workspace_id"].as_i64();
            let app = args["app"].as_str();
            let l = query("clients").await?;
            let windows = l
                .as_array()
                .ok_or_else(|| err("backend_failed", "Invalid inventory"))?
                .iter()
                .filter(|w| {
                    work.is_none_or(|id| ws(w) == id)
                        && app.is_none_or(|s| w["class"].as_str() == Some(s))
                })
                .filter_map(|w| win_summary(w, f.as_deref(), titles))
                .collect::<Vec<_>>();
            Ok(ToolOutput::json(
                json!({"state":"NO_EFFECT","backend":"hyprland-ipc","windows":windows}),
            ))
        }
        "focus_workspace" => {
            let id = integer(&args, "workspace_id", 1, i32::MAX as i64)?;
            workspace_exists(id).await?;
            let target = json!({"workspace_id":id});
            if query("activeworkspace").await?["id"].as_i64() == Some(id) {
                return Ok(unchanged(target));
            }
            dispatch(&format!("hl.dsp.focus({{ workspace = {id} }})")).await?;
            let verified = query("activeworkspace")
                .await
                .ok()
                .is_some_and(|v| v["id"].as_i64() == Some(id));
            Ok(receipt(target, verified, "Active workspace ID"))
        }
        "focus_window" | "move_window" | "resize_window" | "set_window_state" | "close_window" => {
            window_action(name, &args).await
        }
        "capture_screen" | "capture_region" | "capture_window" => {
            capture::capture(name, &args, true).await
        }
        "list_apps" | "launch_app" | "list_packages" | "package_info" => {
            catalog::call(name, &args).await
        }
        "wait_for" => wait_for(&args).await,
        _ => Err(err("unsupported", "Unknown desktop tool")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn id_includes_all_identity_fields() {
        let a = json!({"stableId":"1","address":"0x1","pid":50,"class":"demo"});
        let mut b = a.clone();
        b["pid"] = json!(51);
        assert_ne!(window_id(&a).ok(), window_id(&b).ok());
        assert_eq!(window_id(&a).ok(), window_id(&a).ok());
    }
    #[test]
    fn unknown_window_not_observed() {
        assert!(!observed("win-ffffffffffffffff"));
        remember_window("win-regression");
        assert!(observed("win-regression"));
    }
    #[test]
    fn no_false_absence() {
        let list = json!([{"stableId":"bad!", "address":"0x1","pid":50,"class":"demo"}]);
        assert!(observed_absence(&list, "win-a").is_err());
        assert!(observed_absence(&json!([]), "win-a").unwrap());
        assert!(stable_selector(&list[0]).is_err());
    }
    #[test]
    fn reject_address_injection() {
        for a in ["0x", "0x1\"", "0xG", "", "x"] {
            assert!(address(&json!({"address":a})).is_err());
        }
    }
}
