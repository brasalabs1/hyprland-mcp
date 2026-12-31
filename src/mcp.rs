//! Official MCP SDK transport, typed argument validation, and bounded local dispatch.
use crate::{ToolError, ToolOutput};
use base64::{Engine, engine::general_purpose::STANDARD};
use rmcp::{ErrorData, RoleServer, ServerHandler, model::*, service::RequestContext};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::{File, OpenOptions},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

macro_rules! args {
    ($name:ident { $($field:ident : $ty:ty),* $(,)? }) => {
        #[allow(dead_code)]
        #[derive(Deserialize, JsonSchema)]
        #[serde(deny_unknown_fields)]
        struct $name { $($field: $ty),* }
    };
}
args!(Empty {});
args!(Window { window_id: String });
args!(WindowList { workspace_id: Option<i64>, app: Option<String>, include_title: Option<bool> });
args!(Workspace { workspace_id: i64 });
args!(MoveWindow {
    window_id: String,
    workspace_id: i64
});
args!(Resize {
    window_id: String,
    width: u32,
    height: u32
});
args!(WindowState { window_id: String, floating: Option<bool>, maximized: Option<bool>, fullscreen: Option<bool> });
args!(Close {
    window_id: String,
    confirm: bool
});
#[allow(dead_code)]
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
enum OutputId {
    String(String),
    Number(i64),
}
args!(CaptureScreen { output_id: Option<OutputId>, format: Option<String>, quality: Option<u8>, max_edge: Option<u32> });
args!(Rect {
    x: i32,
    y: i32,
    width: u32,
    height: u32
});
args!(CaptureRegion { snapshot_id: String, rect: Rect, format: Option<String>, quality: Option<u8> });
args!(CaptureWindow { window_id: String, format: Option<String>, quality: Option<u8> });
args!(Point { x: i32, y: i32 });
args!(Pointer {
    window_id: String,
    snapshot_id: String,
    point: Point
});
args!(Click { window_id: String, snapshot_id: String, point: Point, button: Option<String>, count: Option<u8> });
args!(Drag { window_id: String, snapshot_id: String, points: Vec<Point>, duration_ms: u32, button: Option<String> });
args!(Scroll {
    window_id: String,
    snapshot_id: String,
    point: Point,
    axis: String,
    amount: i32
});
args!(TypeText { window_id: String, text: String, delivery: Option<String> });
args!(PressKey { window_id: String, key: String, modifiers: Option<Vec<String>>, delivery: Option<String>, allow_submit: Option<bool> });
args!(Tree { window_id: String, max_depth: Option<u32>, max_nodes: Option<u32> });
args!(Activate { window_id: String, observation_id: String, node_id: String, action_index: Option<u32>, selection_index: Option<u32> });
args!(EditElement {
    window_id: String,
    observation_id: String,
    node_id: String,
    value: String
});
args!(Search { query: Option<String> });
args!(Launch {
    application_id: String
});
args!(Package { name: String });
args!(WaitFor { window_id: Option<String>, predicate: String, timeout_ms: Option<u64> });
args!(Cancel {
    operation_id: String
});

#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum EffectState {
    NoEffect,
    AppliedVerified,
    AppliedUnverified,
    Unknown,
}

#[derive(Serialize, JsonSchema)]
struct Receipt<'a> {
    operation: &'a str,
    request_id: &'a str,
    elapsed_ms: u64,
    state: EffectState,
    result: Value,
}

#[derive(Clone, Copy)]
struct Guide {
    uri: &'static str,
    title: &'static str,
    text: &'static str,
}

macro_rules! guide {
    ($name:literal, $title:literal) => {
        Guide {
            uri: concat!("hyprland://guide/", $name),
            title: $title,
            text: include_str!(concat!("../resources/", $name, ".md")),
        }
    };
}

const GUIDES: &[Guide] = &[
    guide!("overview", "Safe desktop interaction overview"),
    guide!("apps", "Discover and launch applications"),
    guide!("windows", "Select, focus, move and resize windows"),
    guide!("vision", "Capture and interpret desktop observations"),
    guide!("input", "Keyboard and pointer workflows"),
    guide!("accessibility", "Semantic desktop interaction"),
    guide!("tabs", "Select and manage application tabs"),
    guide!("background", "Work without taking focus when supported"),
    guide!(
        "recovery",
        "Recovery from stale targets and uncertain effects"
    ),
    guide!("packages", "Inspect installed packages"),
];

fn list_guides() -> ListResourcesResult {
    ListResourcesResult::with_all_items(
        GUIDES
            .iter()
            .map(|g| {
                Resource::new(g.uri, g.uri.rsplit('/').next().expect("static guide URI"))
                    .with_title(g.title)
                    .with_description("Read-only procedural guide; does not execute tools.")
                    .with_mime_type("text/markdown")
                    .with_size(g.text.len() as u64)
            })
            .collect(),
    )
}

fn read_guide(uri: &str) -> Result<ReadResourceResult, ErrorData> {
    let guide = GUIDES
        .iter()
        .find(|g| g.uri == uri)
        .ok_or_else(|| ErrorData::resource_not_found("Unknown guide resource", None))?;
    Ok(ReadResourceResult::new(vec![
        ResourceContents::text(guide.text, guide.uri).with_mime_type("text/markdown"),
    ]))
}

#[derive(Clone, Copy)]
enum Domain {
    Desktop,
    Input,
    Accessibility,
    Core,
}

struct Entry {
    tool: Tool,
    validate: fn(&Value) -> bool,
    domain: Domain,
    mutate: bool,
}

fn validate<T: serde::de::DeserializeOwned>(value: &Value) -> bool {
    serde_json::from_value::<T>(value.clone()).is_ok()
}

fn entry<T: JsonSchema + serde::de::DeserializeOwned>(
    name: &'static str,
    desc: &'static str,
    domain: Domain,
    mutate: bool,
) -> Entry {
    let schema =
        serde_json::to_value(schemars::schema_for!(T)).expect("Schemars schema serializes to JSON");
    let schema = schema.as_object().expect("object schema").clone();
    let annotations = ToolAnnotations::new().read_only(!mutate);
    Entry {
        tool: Tool::new(name, desc, schema)
            .with_annotations(annotations)
            .with_output_schema::<Receipt<'static>>(),
        validate: validate::<T>,
        domain,
        mutate,
    }
}

fn catalog() -> Vec<Entry> {
    use Domain::*;
    vec![
        entry::<Empty>(
            "desktop_status",
            "Report desktop availability and backend capability limits.",
            Desktop,
            false,
        ),
        entry::<Cancel>(
            "desktop_cancel",
            "Request best-effort cancellation by typed operation ID (integer:1 or string:1). Running backends are not interrupted; effect may occur.",
            Core,
            false,
        ),
        entry::<Empty>(
            "list_monitors",
            "List monitor geometry and transforms.",
            Desktop,
            false,
        ),
        entry::<Empty>(
            "list_workspaces",
            "List workspace identities and active state.",
            Desktop,
            false,
        ),
        entry::<WindowList>(
            "list_windows",
            "List mapped windows and observation-scoped identities; title is opt-in.",
            Desktop,
            false,
        ),
        entry::<Empty>(
            "active_window",
            "Observe active window identity and geometry.",
            Desktop,
            false,
        ),
        entry::<Workspace>(
            "focus_workspace",
            "Focus an exact workspace.",
            Desktop,
            true,
        ),
        entry::<Window>(
            "focus_window",
            "Focus an exact observed window.",
            Desktop,
            true,
        ),
        entry::<MoveWindow>(
            "move_window",
            "Move an exact observed window to a workspace.",
            Desktop,
            true,
        ),
        entry::<Resize>(
            "resize_window",
            "Resize a window to exact logical dimensions.",
            Desktop,
            true,
        ),
        entry::<WindowState>(
            "set_window_state",
            "Change one window state: floating, maximized, or fullscreen.",
            Desktop,
            true,
        ),
        entry::<Close>(
            "close_window",
            "Request close of an exact window after explicit confirmation; never force quit.",
            Desktop,
            true,
        ),
        entry::<CaptureScreen>(
            "capture_screen",
            "Capture an explicitly requested monitor or screen, returning a bounded image.",
            Desktop,
            false,
        ),
        entry::<CaptureRegion>(
            "capture_region",
            "Capture a region in a fresh observation, with coordinate metadata.",
            Desktop,
            false,
        ),
        entry::<CaptureWindow>(
            "capture_window",
            "Capture an observed window; hidden content may be stale.",
            Desktop,
            false,
        ),
        entry::<Pointer>(
            "move_pointer",
            "Move the shared cursor within an exact fresh window observation.",
            Input,
            true,
        ),
        entry::<Click>(
            "click",
            "Click a fresh observed point in an explicitly targeted window.",
            Input,
            true,
        ),
        entry::<Drag>(
            "drag",
            "Drag within a fresh observed window using a bounded path.",
            Input,
            true,
        ),
        entry::<Scroll>(
            "scroll",
            "Scroll vertically or horizontally in a fresh observed window.",
            Input,
            true,
        ),
        entry::<TypeText>(
            "type_text",
            "Type text in an explicit window; no implicit submit.",
            Input,
            true,
        ),
        entry::<PressKey>(
            "press_key",
            "Send a key with explicit modifiers to an exact window.",
            Input,
            true,
        ),
        entry::<Tree>(
            "accessibility_tree",
            "Observe bounded semantic nodes within an exact authorized window.",
            Accessibility,
            false,
        ),
        entry::<Activate>(
            "activate_element",
            "Invoke an observed semantic node action or select an observed child.",
            Accessibility,
            true,
        ),
        entry::<EditElement>(
            "set_element_text",
            "Set text for an observed editable non-secret semantic node.",
            Accessibility,
            true,
        ),
        entry::<Search>(
            "list_apps",
            "Search installed application IDs and names.",
            Desktop,
            false,
        ),
        entry::<Launch>(
            "launch_app",
            "Launch an exact discovered installed application ID.",
            Desktop,
            true,
        ),
        entry::<Search>(
            "list_packages",
            "Query installed Arch packages, read-only.",
            Desktop,
            false,
        ),
        entry::<Package>(
            "package_info",
            "Inspect an exact installed package, read-only.",
            Desktop,
            false,
        ),
        entry::<WaitFor>(
            "wait_for",
            "Observe a bounded wait for a window predicate.",
            Desktop,
            false,
        ),
    ]
}

struct OperationGuard {
    in_flight: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    id: String,
}
impl Drop for OperationGuard {
    fn drop(&mut self) {
        if let Ok(mut map) = self.in_flight.lock() {
            map.remove(&self.id);
        }
    }
}

pub struct DesktopServer {
    entries: Vec<Entry>,
    slots: Arc<Semaphore>,
    in_flight: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    session_id: String,
}

impl Default for DesktopServer {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopServer {
    pub fn new() -> Self {
        Self {
            entries: catalog(),
            slots: Arc::new(Semaphore::new(8)),
            in_flight: Arc::new(Mutex::new(HashMap::new())),
            session_id: uuid::Uuid::new_v4().to_string(),
        }
    }
}

fn mutation_lock() -> Result<File, ToolError> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| ToolError::new("unsupported", "No local user runtime directory"))?;
    // SAFETY: geteuid takes no arguments, does not dereference pointers or
    // modify credentials. It binds the lock to this process's OS identity.
    let uid = unsafe { libc::geteuid() };
    let canonical_runtime = std::path::PathBuf::from("/run/user").join(uid.to_string());
    if std::path::Path::new(&dir) != canonical_runtime {
        return Err(ToolError::new(
            "permission_denied",
            "Runtime directory must match the local systemd user session",
        ));
    }
    let meta = std::fs::symlink_metadata(&dir)
        .map_err(|_| ToolError::new("permission_denied", "Runtime directory unavailable"))?;
    if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(ToolError::new(
            "permission_denied",
            "Runtime directory is not private",
        ));
    }
    let path = std::path::PathBuf::from(dir).join("hyprland-mcp-operation.lock");
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| ToolError::new("permission_denied", "Mutation lock unavailable"))?;
    let lock_meta = f
        .metadata()
        .map_err(|_| ToolError::new("permission_denied", "Cannot verify mutation lock"))?;
    if !lock_meta.is_file() || lock_meta.uid() != meta.uid() || lock_meta.mode() & 0o077 != 0 {
        return Err(ToolError::new("permission_denied", "Unsafe mutation lock"));
    }
    f.try_lock()
        .map_err(|_| ToolError::new("busy", "Another local MCP mutation is in progress"))?;
    Ok(f)
}

fn request_key(value: Value) -> String {
    match value {
        Value::String(s) => format!("string:{s}"),
        Value::Number(n) => format!("integer:{n}"),
        _ => format!("other:{}", uuid::Uuid::new_v4()),
    }
}

// Backend contract: these codes indicate rejection before any event. A backend
// that may have dispatched must instead emit uncertain_effect/backend_failed.
fn error_state(mutate: bool, code: &str) -> &'static str {
    if mutate
        && !matches!(
            code,
            "invalid_argument"
                | "unsupported"
                | "not_found"
                | "ambiguous"
                | "permission_denied"
                | "busy"
                | "stale"
                | "cancelled"
        )
    {
        "UNKNOWN"
    } else {
        "NO_EFFECT"
    }
}

fn outcome(name: &str, id: &str, start: Instant, state: &str, payload: Value) -> Value {
    let state = match state {
        "NO_EFFECT" => EffectState::NoEffect,
        "APPLIED_VERIFIED" => EffectState::AppliedVerified,
        "APPLIED_UNVERIFIED" => EffectState::AppliedUnverified,
        _ => EffectState::Unknown,
    };
    serde_json::to_value(Receipt {
        operation: name,
        request_id: id,
        elapsed_ms: start.elapsed().as_millis().min(u64::MAX as u128) as u64,
        state,
        result: payload,
    })
    .expect("receipt serializes")
}

fn error_response(
    name: &str,
    id: &str,
    start: Instant,
    state: &str,
    error: ToolError,
) -> CallToolResponse {
    let receipt = outcome(
        name,
        id,
        start,
        state,
        json!({"error":{"code":error.code,"message":error.message}}),
    );
    let mut result = CallToolResult::error(vec![ContentBlock::text(receipt.to_string())]);
    result.structured_content = Some(receipt);
    result.into()
}

fn success_response(
    name: &str,
    id: &str,
    start: Instant,
    mutate: bool,
    output: ToolOutput,
) -> CallToolResponse {
    let confirmed = output
        .data
        .get("state")
        .or_else(|| output.data.get("status"))
        .and_then(Value::as_str);
    let state = match confirmed {
        Some("NO_EFFECT") => "NO_EFFECT",
        Some("APPLIED_VERIFIED") => "APPLIED_VERIFIED",
        Some("APPLIED_UNVERIFIED") => "APPLIED_UNVERIFIED",
        Some("UNKNOWN") => "UNKNOWN",
        _ if mutate => "APPLIED_UNVERIFIED",
        _ => "NO_EFFECT",
    };
    let receipt = outcome(name, id, start, state, output.data);
    let serialized = receipt.to_string();
    if serialized.len() > 2 * 1024 * 1024 {
        return error_response(
            name,
            id,
            start,
            if mutate { "UNKNOWN" } else { "NO_EFFECT" },
            ToolError::new("backend_failed", "Structured result exceeds output limit"),
        );
    }
    let mut content = vec![ContentBlock::text(serialized)];
    if let Some((bytes, mime)) = output.image {
        if bytes.len() > 16 * 1024 * 1024 || !matches!(mime.as_str(), "image/jpeg" | "image/png") {
            return error_response(
                name,
                id,
                start,
                if mutate { "UNKNOWN" } else { "NO_EFFECT" },
                ToolError::new("backend_failed", "Invalid or oversized image result"),
            );
        }
        content.push(ContentBlock::image(STANDARD.encode(bytes), mime));
    }
    let mut result = CallToolResult::success(content);
    result.structured_content = Some(receipt);
    result.into()
}

impl ServerHandler for DesktopServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().enable_resources().build())
            .with_server_info(Implementation::new("hyprland-mcp", env!("CARGO_PKG_VERSION")))
            .with_instructions("Authorized local Hyprland operations only. Select explicit targets, use fresh observations, respect user focus, and never replay uncertain mutations. Read hyprland://guide/overview for procedural guidance; resources do not execute actions.")
    }

    async fn list_resources(
        &self,
        request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        if request.as_ref().and_then(|r| r.cursor.as_ref()).is_some() {
            return Err(ErrorData::invalid_params(
                "Unexpected resources/list cursor",
                None,
            ));
        }
        Ok(list_guides())
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        Ok(read_guide(&request.uri)?.into())
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.entries
            .iter()
            .find(|e| e.tool.name == name)
            .map(|e| e.tool.clone())
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        if request.as_ref().and_then(|r| r.cursor.as_ref()).is_some() {
            return Err(ErrorData::invalid_params(
                "Unexpected tools/list cursor",
                None,
            ));
        }
        Ok(ListToolsResult::with_all_items(
            self.entries.iter().map(|e| e.tool.clone()).collect(),
        ))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let start = Instant::now();
        let name = request.name.into_owned();
        let id = request_key(
            serde_json::to_value(&context.id)
                .map_err(|_| ErrorData::invalid_params("Invalid request ID", None))?,
        );
        let Some(entry) = self.entries.iter().find(|e| e.tool.name == name) else {
            return Err(ErrorData::invalid_params("Unknown desktop tool", None));
        };
        let args = Value::Object(request.arguments.unwrap_or_default());
        if serde_json::to_vec(&args).map_or(true, |bytes| bytes.len() > 64 * 1024)
            || !(entry.validate)(&args)
        {
            return Ok(error_response(
                &name,
                &id,
                start,
                "NO_EFFECT",
                ToolError::new("invalid_argument", "Invalid or oversized tool arguments"),
            ));
        }
        if matches!(entry.domain, Domain::Core) {
            let target = args["operation_id"].as_str().unwrap_or_default();
            let op = self
                .in_flight
                .lock()
                .ok()
                .and_then(|map| map.get(target).cloned());
            if let Some(flag) = op {
                flag.store(true, Ordering::Release);
                return Ok(success_response(
                    &name,
                    &id,
                    start,
                    false,
                    ToolOutput::json(
                        json!({"operation_id":target,"cancellation_requested":true,"cancellation_state":"REQUESTED_NOT_INTERRUPTED",
                        "state":"NO_EFFECT","note":"Running backend may finish; no already delivered action can be reversed."}),
                    ),
                ));
            }
            return Ok(error_response(
                &name,
                &id,
                start,
                "NO_EFFECT",
                ToolError::new("not_found", "No active operation with that ID"),
            ));
        }
        let Ok(permit) = Arc::clone(&self.slots).try_acquire_owned() else {
            return Ok(error_response(
                &name,
                &id,
                start,
                "NO_EFFECT",
                ToolError::new("busy", "Local operation capacity reached"),
            ));
        };
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut map = self
                .in_flight
                .lock()
                .map_err(|_| ErrorData::internal_error("Operation registry unavailable", None))?;
            if map.contains_key(&id) {
                return Ok(error_response(
                    &name,
                    &id,
                    start,
                    "NO_EFFECT",
                    ToolError::new("busy", "Request ID already active"),
                ));
            }
            map.insert(id.clone(), Arc::clone(&cancel));
        }
        let guard = OperationGuard {
            in_flight: Arc::clone(&self.in_flight),
            id: id.clone(),
        };
        let domain = entry.domain;
        let mutate = entry.mutate;
        let n = name.clone();
        let flag = Arc::clone(&cancel);
        // Keep the operation and lock alive until all backend work completes, even
        // if the transport caller times out. Never replay an uncertain mutation.
        let task = tokio::spawn(async move {
            let _permit = permit;
            let _guard = guard;
            let _lock = if mutate { Some(mutation_lock()?) } else { None };
            if flag.load(Ordering::Acquire) {
                return Err(ToolError::new(
                    "cancelled",
                    "Operation cancelled before dispatch",
                ));
            }
            match domain {
                Domain::Desktop => crate::desktop::call(&n, args).await,
                Domain::Input => crate::input::call(&n, args).await,
                Domain::Accessibility => crate::accessibility::call(&n, args).await,
                Domain::Core => unreachable!(),
            }
        });
        let result = tokio::select! {
            _ = context.ct.cancelled() => {
                cancel.store(true, Ordering::Release);
                return Ok(error_response(&name, &id, start, if mutate {"UNKNOWN"} else {"NO_EFFECT"},
                    ToolError::new("cancelled","Cancellation requested; operation may have reached backend")));
            }
            result = tokio::time::timeout(Duration::from_secs(15), task) => result,
        };
        let mut output = match result {
            Ok(Ok(Ok(output))) => output,
            Ok(Ok(Err(error))) => {
                let state = error_state(mutate, &error.code);
                return Ok(error_response(&name, &id, start, state, error));
            }
            _ => {
                return Ok(error_response(
                    &name,
                    &id,
                    start,
                    if mutate { "UNKNOWN" } else { "NO_EFFECT" },
                    ToolError::new(
                        "deadline_exceeded",
                        "Backend did not return a verified result; do not replay",
                    ),
                ));
            }
        };
        if cancel.load(Ordering::Acquire) && mutate {
            return Ok(error_response(
                &name,
                &id,
                start,
                "UNKNOWN",
                ToolError::new(
                    "cancelled",
                    "Cancellation requested during dispatch; effect may have occurred",
                ),
            ));
        }
        if name == "desktop_status"
            && let Some(obj) = output.data.as_object_mut()
        {
            obj.insert("session_id".into(), json!(self.session_id));
            obj.insert("cancellation".into(), json!({"queued":"cancel_before_dispatch","in_flight":"request_only_not_interrupted","timeout":"effect_unknown_lock_retained_until_backend_returns"}));
        }
        Ok(success_response(&name, &id, start, mutate, output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_tool_ids_unique_and_no_shell() {
        let entries = catalog();
        assert_eq!(entries.len(), 29);
        let mut names = std::collections::HashSet::new();
        for entry in entries {
            assert!(names.insert(entry.tool.name.clone()));
            assert_ne!(entry.tool.name, "exec");
            assert_ne!(entry.tool.name, "shell");
        }
    }
    #[test]
    fn guides_are_static_exact_and_nonempty() {
        let list = list_guides();
        assert_eq!(list.resources.len(), 10);
        let mut uris = std::collections::HashSet::new();
        for resource in list.resources {
            assert!(uris.insert(resource.uri.clone()));
            assert!(resource.uri.starts_with("hyprland://guide/"));
            let contents = read_guide(&resource.uri).unwrap().contents;
            let encoded = serde_json::to_value(contents).unwrap();
            assert_eq!(encoded[0]["uri"], resource.uri);
            assert_eq!(encoded[0]["mimeType"], "text/markdown");
            assert!(!encoded[0]["text"].as_str().unwrap().trim().is_empty());
        }
        for uri in [
            "file:///etc/passwd",
            "hyprland://guide/../overview",
            "hyprland://guide/overview?x=1",
            "hyprland://guide/unknown",
        ] {
            assert!(read_guide(uri).is_err());
        }
        assert_eq!(catalog().len(), 29);
    }
    #[test]
    fn all_tools_advertise_receipt_schema() {
        for entry in catalog() {
            let schema = entry.tool.output_schema.expect("output schema exists");
            assert_eq!(schema["type"], "object");
            for field in ["operation", "request_id", "elapsed_ms", "state", "result"] {
                assert!(schema["properties"].get(field).is_some(), "missing {field}");
            }
        }
    }
    #[test]
    fn distinct_request_id_types() {
        assert_ne!(request_key(json!(1)), request_key(json!("1")));
        assert_eq!(request_key(json!(1)), "integer:1");
        assert_eq!(request_key(json!("1")), "string:1");
    }
    #[test]
    fn strict_input_validation() {
        let entries = catalog();
        let click = entries.iter().find(|e| e.tool.name == "click").unwrap();
        assert!((click.validate)(
            &json!({"window_id":"w","snapshot_id":"s","point":{"x":3,"y":4}})
        ));
        assert!(!(click.validate)(
            &json!({"window_id":"w","snapshot_id":"s","point":{"x":3,"y":4},"command":"sh"})
        ));
        assert!(!(click.validate)(
            &json!({"window_id":"w","point":{"x":3,"y":4}})
        ));
        let text = entries.iter().find(|e| e.tool.name == "type_text").unwrap();
        assert!(!(text.validate)(&json!({"window_id":"w","text":3})));
        assert!((text.validate)(&json!({"window_id":"w","text":"sample"})));
    }
    #[tokio::test]
    async fn timeout_does_not_abandon_operation_lease() {
        let in_flight = Arc::new(Mutex::new(HashMap::new()));
        let id = "integer:42".to_string();
        let flag = Arc::new(AtomicBool::new(false));
        in_flight
            .lock()
            .unwrap()
            .insert(id.clone(), Arc::clone(&flag));
        let guard = OperationGuard {
            in_flight: Arc::clone(&in_flight),
            id: id.clone(),
        };
        let slots = Arc::new(Semaphore::new(1));
        let permit = Arc::clone(&slots).try_acquire_owned().unwrap();
        let (finish_tx, finish_rx) = tokio::sync::oneshot::channel();
        let (done_tx, done_rx) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            let guard = guard;
            let permit = permit;
            let _ = finish_rx.await;
            drop(guard);
            drop(permit);
            done_tx.send(()).unwrap();
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(1), task)
                .await
                .is_err()
        );
        assert!(in_flight.lock().unwrap().contains_key(&id));
        assert_eq!(slots.available_permits(), 0);
        flag.store(true, Ordering::Release);
        finish_tx.send(()).unwrap();
        done_rx.await.unwrap();
        assert!(!in_flight.lock().unwrap().contains_key(&id));
        assert_eq!(slots.available_permits(), 1);
    }

    #[test]
    fn stale_preflight_is_no_effect() {
        assert_eq!(error_state(true, "stale"), "NO_EFFECT");
        assert_eq!(error_state(true, "uncertain_effect"), "UNKNOWN");
        assert_eq!(error_state(true, "backend_failed"), "UNKNOWN");
    }

    #[test]
    fn unverified_mutation_never_claims_verified() {
        let response = success_response(
            "click",
            "1",
            Instant::now(),
            true,
            ToolOutput::json(json!({"backend":"test","accepted":true})),
        );
        let CallToolResponse::Complete(result) = response else {
            panic!("expected complete result")
        };
        let encoded = serde_json::to_value(result).unwrap();
        assert_eq!(encoded["structuredContent"]["state"], "APPLIED_UNVERIFIED");
    }
    #[test]
    fn image_mime_and_size_are_bounded() {
        let response = success_response(
            "capture",
            "1",
            Instant::now(),
            false,
            ToolOutput::image(json!({}), vec![1, 2, 3], "text/html"),
        );
        let CallToolResponse::Complete(result) = response else {
            panic!("expected complete result")
        };
        let encoded = serde_json::to_value(result).unwrap();
        assert_eq!(encoded["isError"], true);
    }
}
