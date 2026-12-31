//! Scoped AT-SPI adapter. Compatibility backend uses the validated system GI
//! runtime without adding a persistent service or modifying desktop settings.
use crate::{ToolError, ToolOutput};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    process::Stdio,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};

const BRIDGE: &str = include_str!("accessibility/bridge.py");
const MAX_BYTES: usize = 512 * 1024;
const TTL: Duration = Duration::from_secs(30);

#[derive(Clone)]
struct Observation {
    window_id: String,
    pid: u64,
    title: String,
    max_depth: u64,
    max_nodes: u64,
    created: Instant,
    nodes: HashMap<String, Value>,
}
static OBSERVATIONS: OnceLock<Mutex<HashMap<String, Observation>>> = OnceLock::new();

fn error(code: &str, message: &str) -> ToolError {
    ToolError::new(code, message)
}
fn cache() -> &'static Mutex<HashMap<String, Observation>> {
    OBSERVATIONS.get_or_init(|| Mutex::new(HashMap::new()))
}
fn param<'a>(args: &'a Value, name: &str) -> Result<&'a str, ToolError> {
    args.get(name)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 4096)
        .ok_or_else(|| error("invalid_argument", "Missing or invalid string parameter"))
}
fn bound(args: &Value, name: &str, default: u64, min: u64, max: u64) -> Result<u64, ToolError> {
    let n = match args.get(name) {
        Some(v) if !v.is_null() => v
            .as_u64()
            .ok_or_else(|| error("invalid_argument", "Invalid numeric parameter"))?,
        _ => default,
    };
    if !(min..=max).contains(&n) {
        return Err(error(
            "invalid_argument",
            "Numeric parameter exceeds bounds",
        ));
    }
    Ok(n)
}

async fn invoke(request: &Value, mutation: bool) -> Result<Value, ToolError> {
    let mut cmd = Command::new("python3");
    cmd.args(["-I", "-B", "-c", BRIDGE])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|_| error("unsupported", "AT-SPI compatibility runtime unavailable"))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| error("backend_failed", "Bridge stdin unavailable"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| error("backend_failed", "Bridge stdout unavailable"))?;
    let bytes =
        serde_json::to_vec(request).map_err(|_| error("invalid_argument", "Invalid request"))?;
    if bytes.len() > 65536 {
        return Err(error("invalid_argument", "Request exceeds bounds"));
    }
    let result = tokio::time::timeout(Duration::from_secs(4), async {
        stdin.write_all(&bytes).await?;
        stdin.shutdown().await?;
        drop(stdin);
        let mut body = Vec::new();
        stdout
            .take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut body)
            .await?;
        let status = child.wait().await?;
        Ok::<_, std::io::Error>((status, body))
    })
    .await;
    let (status, body) = match result {
        Ok(Ok(v)) => v,
        Ok(Err(_)) => {
            return Err(error(
                if mutation {
                    "uncertain_effect"
                } else {
                    "backend_failed"
                },
                "AT-SPI bridge I/O failed; do not retry mutation",
            ));
        }
        Err(_) => {
            return Err(error(
                if mutation {
                    "uncertain_effect"
                } else {
                    "deadline_exceeded"
                },
                "AT-SPI timed out; do not retry mutation",
            ));
        }
    };
    if !status.success() || body.len() > MAX_BYTES {
        return Err(error(
            if mutation {
                "uncertain_effect"
            } else {
                "backend_failed"
            },
            "AT-SPI bridge response unavailable or too large",
        ));
    }
    let result: Value = serde_json::from_slice(&body).map_err(|_| {
        error(
            if mutation {
                "uncertain_effect"
            } else {
                "backend_failed"
            },
            "Invalid AT-SPI bridge response",
        )
    })?;
    if result["ok"] != true {
        let mut code = result["code"].as_str().unwrap_or("backend_failed");
        if mutation && code == "backend_failed" {
            code = "uncertain_effect";
        }
        return Err(error(
            code,
            result["message"]
                .as_str()
                .unwrap_or("AT-SPI operation failed"),
        ));
    }
    Ok(result["result"].clone())
}

pub(crate) fn require_nonsensitive_class(window: &Value) -> Result<(), ToolError> {
    // Never inspect terminal/password-manager surfaces via this adapter or recording.
    let class = window["class"].as_str().unwrap_or("").to_lowercase();
    if [
        "keepass",
        "1password",
        "bitwarden",
        "lock",
        "kitty",
        "foot",
        "alacritty",
        "terminal",
        "wezterm",
    ]
    .iter()
    .any(|p| class.contains(*p))
    {
        return Err(error(
            "permission_denied",
            "Sensitive or terminal surface is not eligible",
        ));
    }
    Ok(())
}

fn target(window: &Value) -> Result<(u64, String), ToolError> {
    let pid = window["pid"]
        .as_u64()
        .filter(|x| *x > 0)
        .ok_or_else(|| error("unsupported", "Window process identity unavailable"))?;
    let title = window["title"]
        .as_str()
        .filter(|x| !x.is_empty() && x.len() <= 1024)
        .ok_or_else(|| error("unsupported", "Window title identity unavailable"))?;
    require_nonsensitive_class(window)?;
    Ok((pid, title.to_owned()))
}

/// Best-effort AT-SPI guard for an exact target's focused element. Unknown or
/// incomplete focus discovery is denied; a successful result does not prove
/// custom/inaccessible controls cannot contain secrets.
pub async fn require_nonsensitive_focus(window_id: &str) -> Result<(), ToolError> {
    crate::desktop::require_unlocked().await?;
    let window = crate::desktop::resolve_window(window_id).await?;
    let (pid, title) = target(&window)?;
    invoke(
        &json!({"op":"focused_guard","pid":pid,"title":title}),
        false,
    )
    .await?;
    crate::desktop::require_unlocked().await?;
    let after = crate::desktop::resolve_window(window_id).await?;
    if target(&after)? != (pid, title) {
        return Err(error(
            "stale",
            "Window changed during focused element guard",
        ));
    }
    Ok(())
}

pub async fn call(name: &str, args: Value) -> Result<ToolOutput, ToolError> {
    crate::desktop::require_unlocked().await?;
    let window_id = param(&args, "window_id")?;
    let window = crate::desktop::resolve_window(window_id).await?;
    let (pid, title) = target(&window)?;
    if name == "accessibility_tree" {
        let max_depth = bound(&args, "max_depth", 8, 1, 16)?;
        let max_nodes = bound(&args, "max_nodes", 128, 1, 256)?;
        let mut result = invoke(
            &json!({"op":"tree","pid":pid,"title":title,
            "max_depth":max_depth,"max_nodes":max_nodes}),
            false,
        )
        .await?;
        let truncated = result["truncated"].as_bool().unwrap_or(true);
        let entries = result["nodes"]
            .as_array_mut()
            .ok_or_else(|| error("backend_failed", "Invalid AT-SPI node list"))?;
        let mut nodes = HashMap::new();
        for entry in entries.iter_mut() {
            let o = entry
                .as_object_mut()
                .ok_or_else(|| error("backend_failed", "Invalid AT-SPI node"))?;
            let identity = o
                .remove("identity")
                .ok_or_else(|| error("backend_failed", "Missing node identity"))?;
            let node_id = uuid::Uuid::new_v4().to_string();
            o.insert("node_id".into(), json!(node_id));
            nodes.insert(node_id, identity);
        }
        let observation_id = uuid::Uuid::new_v4().to_string();
        // Confirm compositor identity still resolves after discovery before recording.
        crate::desktop::require_unlocked().await?;
        let after = crate::desktop::resolve_window(window_id).await?;
        if target(&after)? != (pid, title.clone()) {
            return Err(error("stale", "Window changed during observation"));
        }
        {
            let mut lock = cache()
                .lock()
                .map_err(|_| error("backend_failed", "Observation cache unavailable"))?;
            lock.retain(|_, v| v.created.elapsed() < TTL);
            if lock.len() >= 16 {
                let old = lock
                    .iter()
                    .min_by_key(|(_, v)| v.created)
                    .map(|(k, _)| k.clone());
                if let Some(old) = old {
                    lock.remove(&old);
                }
            }
            lock.insert(
                observation_id.clone(),
                Observation {
                    window_id: window_id.into(),
                    pid,
                    title,
                    max_depth,
                    max_nodes,
                    created: Instant::now(),
                    nodes,
                },
            );
        }
        return Ok(ToolOutput::json(
            json!({"state":"APPLIED_VERIFIED","backend":"atspi-pygobject",
            "observation_id":observation_id,"window_id":window_id,"nodes":entries,
            "ttl_ms":TTL.as_millis(),"bounded":true,"truncated":truncated}),
        ));
    }
    if name != "activate_element" && name != "set_element_text" {
        return Err(error("unsupported", "Unknown accessibility tool"));
    }
    let observation_id = param(&args, "observation_id")?;
    let node_id = param(&args, "node_id")?;
    let observation = cache()
        .lock()
        .map_err(|_| error("backend_failed", "Observation cache unavailable"))?
        .get(observation_id)
        .cloned()
        .ok_or_else(|| error("stale", "Observation is missing or expired"))?;
    if observation.window_id != window_id
        || observation.pid != pid
        || observation.title != title
        || observation.created.elapsed() >= TTL
    {
        return Err(error(
            "stale",
            "Observation belongs to another or expired window",
        ));
    }
    let identity = observation
        .nodes
        .get(node_id)
        .ok_or_else(|| error("stale", "Node not in observation"))?;
    let mut request = json!({"op":if name=="activate_element"{"activate"}else{"set"},
        "pid":pid,"title":title,"max_depth":observation.max_depth,"max_nodes":observation.max_nodes,
        "identity":identity});
    if name == "activate_element" {
        request["action_index"] = json!(bound(&args, "action_index", 0, 0, 15)?);
        if args.get("selection_index").is_some_and(|v| !v.is_null()) {
            request["selection_index"] = json!(bound(&args, "selection_index", 0, 0, 255)?);
        }
    } else {
        let value = args
            .get("value")
            .and_then(Value::as_str)
            .filter(|s| s.len() <= 4096 && !s.chars().any(char::is_control))
            .ok_or_else(|| error("invalid_argument", "Text value invalid or exceeds bounds"))?;
        request["value"] = json!(value);
    }
    crate::desktop::require_unlocked().await?;
    let after = crate::desktop::resolve_window(window_id).await?;
    if target(&after)? != (pid, title.clone()) {
        return Err(error("stale", "Window changed before action"));
    }
    // One-use observation after any attempted mutation. No replay.
    {
        let mut lock = cache()
            .lock()
            .map_err(|_| error("backend_failed", "Observation cache unavailable"))?;
        if lock.remove(observation_id).is_none() {
            return Err(error("stale", "Observation already consumed"));
        }
    }
    if crate::cancellation_requested() {
        return Err(error(
            "cancelled",
            "Cancellation requested before accessibility dispatch",
        ));
    }
    let result = invoke(&request, true).await?;
    Ok(ToolOutput::json(
        json!({"state":result["state"],"backend":"atspi-pygobject",
        "window_id":window_id,"node_id":node_id}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_numeric_bounds() {
        assert_eq!(bound(&json!({}), "max_nodes", 128, 1, 256).unwrap(), 128);
        assert!(bound(&json!({"max_nodes":257}), "max_nodes", 128, 1, 256).is_err());
        assert!(bound(&json!({"max_nodes":"1"}), "max_nodes", 128, 1, 256).is_err());
    }

    #[test]
    fn rejects_sensitive_classes_and_missing_identity() {
        assert!(target(&json!({"pid":9,"title":"A","class":"KeepassXC"})).is_err());
        assert!(target(&json!({"title":"A","class":"GTK"})).is_err());
        assert_eq!(
            target(&json!({"pid":9,"title":"A","class":"GTK"})).unwrap(),
            (9, "A".into())
        );
    }
}
