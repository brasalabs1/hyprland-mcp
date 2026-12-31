use super::*;
use std::{
    collections::{HashMap, VecDeque},
    sync::{LazyLock, Mutex},
    time::Instant,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: i64,
    y: i64,
    w: i64,
    h: i64,
}
impl Rect {
    fn json(self) -> Value {
        json!({"x":self.x,"y":self.y,"width":self.w,"height":self.h})
    }
    fn contains(self, b: Self) -> bool {
        b.x >= self.x
            && b.y >= self.y
            && b.x + b.w <= self.x + self.w
            && b.y + b.h <= self.y + self.h
    }
    fn point(self, x: i64, y: i64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    fn intersects(self, b: Self) -> bool {
        self.x < b.x + b.w && self.x + self.w > b.x && self.y < b.y + b.h && self.y + self.h > b.y
    }
    fn bounded(self) -> bool {
        self.w > 0
            && self.w <= 4096
            && self.h > 0
            && self.h <= 2160
            && self.x.unsigned_abs() <= 32768
            && self.y.unsigned_abs() <= 32768
    }
}
fn rect_window(v: &Value) -> Result<Rect, ToolError> {
    let num = |n: &Value| {
        n.as_i64()
            .filter(|x| x.unsigned_abs() <= 32768)
            .ok_or_else(|| err("stale", "Window geometry unavailable"))
    };
    let r = Rect {
        x: num(&v["at"][0])?,
        y: num(&v["at"][1])?,
        w: num(&v["size"][0])?,
        h: num(&v["size"][1])?,
    };
    if !r.bounded() {
        return Err(err(
            "unsupported",
            "Window geometry outside supported dimensions",
        ));
    }
    Ok(r)
}
fn rect_monitor(m: &Value) -> Result<Rect, ToolError> {
    if m["scale"].as_f64() != Some(1.0) || m["transform"].as_i64() != Some(0) {
        return Err(err(
            "unsupported",
            "Only unrotated unit-scale output capture verified",
        ));
    }
    let r = Rect {
        x: integer(m, "x", -32768, 32768)?,
        y: integer(m, "y", -32768, 32768)?,
        w: integer(m, "width", 1, 4096)?,
        h: integer(m, "height", 1, 2160)?,
    };
    Ok(r)
}
fn rect_arg(v: &Value) -> Result<Rect, ToolError> {
    Ok(Rect {
        x: integer(v, "x", -32768, 32768)?,
        y: integer(v, "y", -32768, 32768)?,
        w: integer(v, "width", 1, 4096)?,
        h: integer(v, "height", 1, 2160)?,
    })
}
fn monitor_key(v: &Value) -> Value {
    let fields = [
        "id",
        "name",
        "x",
        "y",
        "width",
        "height",
        "scale",
        "transform",
        "activeWorkspace",
        "dpmsStatus",
    ];
    Value::Array(
        v.as_array()
            .unwrap_or(&Vec::new())
            .iter()
            .map(|m| Value::Array(fields.iter().map(|f| m[*f].clone()).collect()))
            .collect(),
    )
}
fn window_key(v: &Value) -> Value {
    json!([
        v["at"],
        v["size"],
        v["workspace"]["id"],
        v["monitor"],
        v["mapped"],
        v["hidden"],
        v["visible"]
    ])
}
fn windows_state(v: &Value) -> HashMap<String, Value> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| window_id(w).ok().map(|id| (id, window_key(w))))
        .collect()
}
#[derive(Clone)]
struct Snapshot {
    id: String,
    created: Instant,
    rect: Rect,
    monitors: Value,
    windows: HashMap<String, Value>,
    target: Option<String>,
    pointer_eligible: bool,
}
fn push_snapshot(q: &mut VecDeque<Snapshot>, frame: Option<Snapshot>) {
    if let Some(frame) = frame {
        q.retain(|s| s.created.elapsed() < Duration::from_secs(30));
        while q.len() >= 32 {
            q.pop_front();
        }
        q.push_back(frame);
    }
}
static SNAPSHOTS: LazyLock<Mutex<VecDeque<Snapshot>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));
fn snapshot(id: &str) -> Result<Snapshot, ToolError> {
    let q = SNAPSHOTS
        .lock()
        .map_err(|_| err("backend_failed", "Snapshot registry unavailable"))?;
    q.iter()
        .find(|s| s.id == id && s.created.elapsed() < Duration::from_secs(30))
        .cloned()
        .ok_or_else(|| {
            err(
                "stale",
                "Capture snapshot absent, expired, or from another session",
            )
        })
}
async fn checked_snapshot(id: &str, w: &Value) -> Result<Snapshot, ToolError> {
    let s = snapshot(id)?;
    let win = window_id(w)?;
    if s.target.as_ref().is_some_and(|x| x != &win)
        || s.windows.get(&win) != Some(&window_key(w))
        || !s.rect.intersects(rect_window(w)?)
    {
        return Err(err(
            "stale",
            "Window identity/geometry did not match capture snapshot",
        ));
    }
    if monitor_key(&query("monitors").await?) != s.monitors {
        return Err(err(
            "stale",
            "Output geometry or workspace changed since capture",
        ));
    }
    Ok(s)
}
pub async fn validate_snapshot(id: &str, w: &Value) -> Result<(), ToolError> {
    checked_snapshot(id, w).await.map(|_| ())
}
pub async fn validate_point(id: &str, w: &Value, x: i64, y: i64) -> Result<(), ToolError> {
    let s = checked_snapshot(id, w).await?;
    if !s.pointer_eligible {
        return Err(err(
            "stale",
            "Pointer actions require an output/region capture or an active toplevel verified before/after; hidden buffers may be stale",
        ));
    }
    let r = rect_window(w)?;
    if !(0..r.w).contains(&x) || !(0..r.h).contains(&y) || !s.rect.point(r.x + x, r.y + y) {
        return Err(err(
            "invalid_argument",
            "Point lies outside observed target rectangle",
        ));
    }
    Ok(())
}
fn jpg_dims(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(..2) != Some(&[0xff, 0xd8]) {
        return None;
    }
    let mut i = 2;
    while i + 3 < bytes.len() {
        if bytes[i] != 0xff {
            return None;
        }
        while i < bytes.len() && bytes[i] == 0xff {
            i += 1;
        }
        let kind = *bytes.get(i)?;
        i += 1;
        if kind == 0xd9 || kind == 0xda {
            return None;
        }
        if kind == 0x01 || (0xd0..=0xd7).contains(&kind) {
            continue;
        }
        let n = u16::from_be_bytes([*bytes.get(i)?, *bytes.get(i + 1)?]) as usize;
        if n < 2 || i + n > bytes.len() {
            return None;
        }
        if matches!(
            kind,
            0xc0 | 0xc1
                | 0xc2
                | 0xc3
                | 0xc5
                | 0xc6
                | 0xc7
                | 0xc9
                | 0xca
                | 0xcb
                | 0xcd
                | 0xce
                | 0xcf
        ) && n >= 7
        {
            let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            return Some((w, h));
        }
        i += n;
    }
    None
}
fn dims(bytes: &[u8], fmt: &str) -> Option<(u32, u32)> {
    if fmt == "jpeg" {
        jpg_dims(bytes)
    } else {
        if bytes.get(..8) != Some(&[137, 80, 78, 71, 13, 10, 26, 10])
            || bytes.get(12..16) != Some(b"IHDR")
        {
            return None;
        }
        Some((
            u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?),
            u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?),
        ))
    }
}
pub(super) async fn capture(
    name: &str,
    args: &Value,
    register_snapshot: bool,
) -> Result<ToolOutput, ToolError> {
    if !register_snapshot && name != "capture_window" {
        return Err(err(
            "invalid_argument",
            "Recording path only accepts exact window capture",
        ));
    }
    require_unlocked().await?;
    let format = args["format"].as_str().unwrap_or("jpeg");
    if !["jpeg", "png"].contains(&format) {
        return Err(err("invalid_argument", "Format must be jpeg or png"));
    }
    let q = args["quality"].as_u64().unwrap_or(75);
    if !(1..=100).contains(&q) {
        return Err(err("invalid_argument", "Quality 1–100"));
    }
    let edge = args["max_edge"].as_u64().unwrap_or(4096);
    if !(64..=4096).contains(&edge) {
        return Err(err("invalid_argument", "max_edge 64–4096"));
    }
    let monitors = query("monitors").await?;
    let mons = monitors
        .as_array()
        .ok_or_else(|| err("backend_failed", "Monitor inventory not array"))?;
    let clients = query("clients").await?;
    let initial = windows_state(&clients);
    let mut target = None;
    let mut pointer_eligible = true;
    let (rect, option, source) = match name {
        "capture_screen" => {
            let m = if args["output_id"].is_null() {
                mons.iter().find(|m| m["focused"] == true)
            } else {
                mons.iter()
                    .find(|m| m["name"] == args["output_id"] || m["id"] == args["output_id"])
            }
            .ok_or_else(|| err("not_found", "Requested output missing"))?;
            let r = rect_monitor(m)?;
            let mon = m["name"]
                .as_str()
                .filter(|x| !x.is_empty() && !x.starts_with('-'))
                .ok_or_else(|| err("backend_failed", "Output name invalid"))?;
            (r, vec!["-o".to_owned(), mon.to_owned()], "output")
        }
        "capture_region" => {
            let s = snapshot(required_string(args, "snapshot_id")?)?;
            if s.target.is_some() || s.monitors != monitor_key(&monitors) {
                return Err(err(
                    "stale",
                    "Output snapshot required; layout must be unchanged",
                ));
            }
            let r = rect_arg(&args["rect"])?;
            if !s.rect.contains(r) {
                return Err(err(
                    "invalid_argument",
                    "Region lies outside authorized source snapshot",
                ));
            }
            let found = mons
                .iter()
                .any(|m| rect_monitor(m).ok().is_some_and(|m| m.contains(r)));
            if !found {
                return Err(err("unsupported", "Region must fit one supported output"));
            }
            (
                r,
                vec!["-g".to_owned(), format!("{},{} {}x{}", r.x, r.y, r.w, r.h)],
                "region",
            )
        }
        "capture_window" => {
            let id = required_string(args, "window_id")?;
            let w = resolve_window(id).await?;
            pointer_eligible = window_id(&query("activewindow").await?).ok().as_deref() == Some(id)
                && w["visible"] == true
                && w["hidden"] == false;
            let r = rect_window(&w)?;
            let m = mons
                .iter()
                .find(|m| m["id"] == w["monitor"])
                .ok_or_else(|| err("unsupported", "Window output not detected"))?;
            rect_monitor(m)?;
            // On Hyprland 0.56 stableId maps ext-foreign-toplevel-list identifier
            // per upstream behavior; grim itself refuses absent or closed handles.
            let stable = w["stableId"]
                .as_str()
                .filter(|s| {
                    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
                })
                .ok_or_else(|| err("unsupported", "Stable foreign toplevel ID unavailable"))?;
            target = Some(id.to_owned());
            (r, vec!["-T".to_owned(), stable.to_owned()], "toplevel")
        }
        _ => return Err(err("unsupported", "Unknown capture tool")),
    };
    if !rect.bounded() {
        return Err(err(
            "unsupported",
            "Capture rectangle outside supported bound",
        ));
    }
    let scale = (edge as f64 / (rect.w.max(rect.h) as f64)).min(1.0);
    let mut argv = vec![
        "-s".to_owned(),
        format!("{scale:.6}"),
        "-t".to_owned(),
        format.to_owned(),
    ];
    if format == "jpeg" {
        argv.extend(["-q".to_owned(), q.to_string()]);
    } else {
        argv.extend(["-l".to_owned(), "1".to_owned()]);
    }
    argv.extend(option);
    argv.push("-".to_owned());
    if let Some(id) = target.as_deref()
        && initial.get(id) != Some(&window_key(&resolve_window(id).await?))
    {
        return Err(err("stale", "Window moved before capture"));
    }
    let bytes = command(
        "grim",
        &argv.iter().map(String::as_str).collect::<Vec<_>>(),
        16 * 1024 * 1024,
        5,
    )
    .await?;
    require_unlocked().await?;
    let (width, height) =
        dims(&bytes, format).ok_or_else(|| err("backend_failed", "Unexpected image encoding"))?;
    if width == 0
        || height == 0
        || width > 4096
        || height > 2160
        || u64::from(width) > edge + 1
        || u64::from(height) > edge + 1
    {
        return Err(err("backend_failed", "Image dimensions violate limits"));
    }
    if monitor_key(&query("monitors").await?) != monitor_key(&monitors) {
        return Err(err("stale", "Output/workspace changed during capture"));
    }
    let post = windows_state(&query("clients").await?);
    if let Some(id) = target.as_deref() {
        pointer_eligible &= window_id(&query("activewindow").await?).ok().as_deref() == Some(id);
    }
    // A window moved or overlap changed, so only unchanged identities may consume a snapshot;
    // if any mapped window geometry changed, no click based on this uncertain frame.
    if post != initial {
        return Err(err("stale", "Window layout changed during capture"));
    }
    if let Some(id) = target.as_ref()
        && !post.contains_key(id)
    {
        return Err(err("stale", "Target disappeared during capture"));
    }
    require_unlocked().await?;
    let sid = if register_snapshot {
        let now = Instant::now();
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
            .to_string();
        let sid = opaque_id("frame", &json!([source, rect.json(), target, nonce]));
        let s = Snapshot {
            id: sid.clone(),
            created: now,
            rect,
            monitors: monitor_key(&monitors),
            windows: post,
            target: target.clone(),
            pointer_eligible,
        };
        let mut q = SNAPSHOTS
            .lock()
            .map_err(|_| err("backend_failed", "Snapshot registry unavailable"))?;
        push_snapshot(&mut q, Some(s));
        Some(sid)
    } else {
        None
    };
    let mime = if format == "jpeg" {
        "image/jpeg"
    } else {
        "image/png"
    };
    Ok(ToolOutput::image(
        json!({"state":"NO_EFFECT","backend":"grim","source":source,"window_id":target,"snapshot_id":sid,"width":width,"height":height,
        "logical_rect":rect.json(),"pixel_to_logical":{"sx":rect.w as f64/width as f64,"sy":rect.h as f64/height as f64},
        "freshness":if source=="toplevel"{if pointer_eligible{"foreground identity observed before/after; buffer freshness not guaranteed"}else{"unverified; hidden surfaces may be stale"}}else{"captured current output"},"pointer_eligible":register_snapshot && pointer_eligible,"snapshot_ttl_ms":if register_snapshot{Some(30000)}else{None}}),
        bytes,
        mime.to_owned(),
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recording_frames_do_not_evict_pointer_snapshots() {
        let mut q = VecDeque::new();
        for i in 0..32 {
            push_snapshot(
                &mut q,
                Some(Snapshot {
                    id: i.to_string(),
                    created: Instant::now(),
                    rect: Rect {
                        x: 0,
                        y: 0,
                        w: 64,
                        h: 64,
                    },
                    monitors: json!([]),
                    windows: HashMap::new(),
                    target: Some("fixture".into()),
                    pointer_eligible: true,
                }),
            );
        }
        for _ in 0..100 {
            push_snapshot(&mut q, None);
        }
        assert_eq!(q.len(), 32);
        assert_eq!(q.front().unwrap().id, "0");
    }
    #[test]
    fn geometry() {
        let r = Rect {
            x: 3,
            y: 5,
            w: 24,
            h: 26,
        };
        assert!(r.contains(Rect {
            x: 3,
            y: 5,
            w: 1,
            h: 1
        }));
        assert!(!r.point(27, 5));
        assert!(!r.contains(Rect {
            x: 2,
            y: 5,
            w: 1,
            h: 1
        }));
    }
    #[test]
    fn png_size() {
        let mut p = vec![137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13];
        p.extend(b"IHDR");
        p.extend(128_u32.to_be_bytes());
        p.extend(64_u32.to_be_bytes());
        assert_eq!(dims(&p, "png"), Some((128, 64)));
        assert_eq!(dims(&[], "png"), None);
    }
    #[test]
    fn jpeg_size() {
        let p = [255, 216, 255, 192, 0, 7, 8, 0, 64, 0, 128];
        assert_eq!(dims(&p, "jpeg"), Some((128, 64)));
        assert_eq!(dims(&p[..5], "jpeg"), None);
    }
}
