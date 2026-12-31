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
#[allow(dead_code)]
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum GuideName {
    Overview,
    Apps,
    Windows,
    Vision,
    Input,
    Accessibility,
    Tabs,
    Background,
    Recovery,
    Packages,
    Recording,
}
args!(DesktopStatus { guide: Option<GuideName> });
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
#[allow(dead_code)]
#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
enum RecordingArgs {
    Start {
        window_id: String,
        #[schemars(range(min = 1, max = 150))]
        duration_seconds: u32,
        #[schemars(range(min = 1, max = 5))]
        fps: Option<u32>,
        /// Explicit recording authorization; must be true.
        confirm: bool,
        /// Reserved for future region support; current backend rejects it.
        region: Option<Rect>,
    },
    Status {
        recording_id: String,
    },
    Stop {
        recording_id: String,
    },
    Frame {
        recording_id: String,
        timestamp_seconds: f64,
    },
    Delete {
        recording_id: String,
    },
}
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
    guide!("recording", "Short authorized window recordings"),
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

// Compatibility for clients that expose tools but cannot invoke MCP resource
// endpoints. Only exact embedded guide names, never paths, dynamic media,
// application data or execution of the documented procedures.
fn guide_tool_output(name: &str) -> Result<ToolOutput, ToolError> {
    let guide = GUIDES
        .iter()
        .find(|g| g.uri.strip_prefix("hyprland://guide/") == Some(name))
        .ok_or_else(|| ToolError::new("invalid_argument", "Unknown static guide"))?;
    Ok(ToolOutput::json(json!({
        "state": "NO_EFFECT", "guide": name, "uri": guide.uri,
        "mime_type": "text/markdown", "text": guide.text,
    })))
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

// Canonical, exact opaque UUIDs only. No percent decoding, filesystem paths,
// queries, fragments or resource aliases.
fn recording_resource_id(uri: &str) -> Option<&str> {
    let id = uri.strip_prefix("hyprland://recording/")?;
    let parsed = uuid::Uuid::parse_str(id).ok()?;
    (parsed.to_string() == id).then_some(id)
}

#[derive(Clone, Copy)]
enum Domain {
    Desktop,
    Input,
    Accessibility,
    Recording,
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
    let mut schema = schema.as_object().expect("object schema").clone();
    // Tagged unions use oneOf; MCP requires the top-level input type to remain object.
    schema.entry("type").or_insert_with(|| json!("object"));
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
        entry::<DesktopStatus>(
            "desktop_status",
            "Report desktop availability and limits, or read one static procedural guide by optional guide name (no desktop observation).",
            Desktop,
            false,
        ),
        entry::<Cancel>(
            "desktop_cancel",
            "Request best-effort cancellation by typed operation ID (integer:1 or string:1). Supported async loops stop at cooperative checkpoints; submitted native actions cannot be interrupted. Effect may occur.",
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
        entry::<RecordingArgs>(
            "recording",
            "Manage explicitly authorized silent scoped window clips: start (1–150s, 1–5fps, confirm=true), status, stop, frame, delete. No audio, continuous capture, region or arbitrary paths.",
            Recording,
            true,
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
            "Scroll vertically in a fresh observed window; horizontal scroll is unsupported and rejected before input.",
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
    video_read_slot: Arc<Semaphore>,
    recording_stop_slot: Arc<Semaphore>,
    in_flight: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    session_id: String,
    legacy_http: bool,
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
            video_read_slot: Arc::new(Semaphore::new(1)),
            recording_stop_slot: Arc::new(Semaphore::new(1)),
            in_flight: Arc::new(Mutex::new(HashMap::new())),
            session_id: uuid::Uuid::new_v4().to_string(),
            legacy_http: false,
        }
    }

    pub fn new_http() -> Self {
        Self {
            legacy_http: true,
            ..Self::new()
        }
    }

    fn acquire_operation_slot(
        &self,
        priority_stop: bool,
    ) -> Result<tokio::sync::OwnedSemaphorePermit, ToolError> {
        let slots = if priority_stop {
            &self.recording_stop_slot
        } else {
            &self.slots
        };
        Arc::clone(slots).try_acquire_owned().map_err(|_| {
            ToolError::new(
                "busy",
                if priority_stop {
                    "Another recording stop request is pending; observe status"
                } else {
                    "Local operation capacity reached"
                },
            )
        })
    }
}

#[derive(Debug)]
struct OperationPolicy {
    mutate: bool,
    desktop_lock: bool,
    priority_stop: bool,
}

fn operation_policy(
    domain: Domain,
    declared_mutate: bool,
    action: Option<&str>,
) -> OperationPolicy {
    let recording = matches!(domain, Domain::Recording);
    let mutate = declared_mutate && !(recording && matches!(action, Some("status" | "frame")));
    OperationPolicy {
        mutate,
        // Clip control modifies the in-memory registry, not physical desktop input.
        desktop_lock: mutate && !(recording && matches!(action, Some("stop" | "delete"))),
        priority_stop: recording && action == Some("stop"),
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
        if bytes.len() > 5 * 1024 * 1024 || !matches!(mime.as_str(), "image/jpeg" | "image/png") {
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
    if serde_json::to_vec(&result).map_or(true, |bytes| {
        bytes.len() > crate::http::MAX_ENCODED_RESPONSE - 1024
    }) {
        return error_response(
            name,
            id,
            start,
            if mutate { "UNKNOWN" } else { "NO_EFFECT" },
            ToolError::new(
                "backend_failed",
                "Encoded MCP result exceeds response envelope limit",
            ),
        );
    }
    result.into()
}

impl ServerHandler for DesktopServer {
    fn supported_protocol_versions(&self) -> std::borrow::Cow<'static, [ProtocolVersion]> {
        if self.legacy_http {
            std::borrow::Cow::Borrowed(&[
                ProtocolVersion::V_2025_03_26,
                ProtocolVersion::V_2025_06_18,
                ProtocolVersion::V_2025_11_25,
            ])
        } else {
            std::borrow::Cow::Borrowed(ProtocolVersion::KNOWN_VERSIONS)
        }
    }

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
        let mut list = list_guides();
        for (id, size) in crate::recording::completed_recordings().await {
            let uri = format!("hyprland://recording/{id}");
            if recording_resource_id(&uri).is_some() && (1..=7 * 1024 * 1024).contains(&size) {
                list.resources.push(
                    Resource::new(uri, format!("recording-{id}"))
                        .with_title("Completed authorized window recording")
                        .with_description("Current-session, silent MP4; expires or can be deleted.")
                        .with_mime_type("video/mp4")
                        .with_size(size as u64),
                );
            }
        }
        Ok(list)
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        if let Some(id) = recording_resource_id(&request.uri) {
            // One bounded video read at a time; no generic URI-to-file mapping.
            let _permit = self
                .video_read_slot
                .try_acquire()
                .map_err(|_| ErrorData::internal_error("Video resource transfer busy", None))?;
            let bytes = crate::recording::read_video(id).await.map_err(|_| {
                ErrorData::resource_not_found("Recording unavailable in this session", None)
            })?;
            if bytes.is_empty() || bytes.len() > 7 * 1024 * 1024 {
                return Err(ErrorData::resource_not_found(
                    "Recording unavailable in this session",
                    None,
                ));
            }
            return Ok(ReadResourceResult::new(vec![
                ResourceContents::blob(STANDARD.encode(bytes), request.uri)
                    .with_mime_type("video/mp4"),
            ])
            .into());
        }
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
        if name == "desktop_status"
            && let Some(guide) = args["guide"].as_str()
        {
            return Ok(match guide_tool_output(guide) {
                Ok(output) => success_response(&name, &id, start, false, output),
                Err(error) => error_response(&name, &id, start, "NO_EFFECT", error),
            });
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
                        json!({"operation_id":target,"cancellation_requested":true,"cancellation_state":"REQUESTED_COOPERATIVE",
                        "state":"NO_EFFECT","note":"Supported async loops check the flag before further effects. Native calls may finish; no already delivered action can be reversed."}),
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
        let domain = entry.domain;
        let action = if matches!(domain, Domain::Recording) {
            args.get("action").and_then(Value::as_str)
        } else {
            None
        };
        let policy = operation_policy(domain, entry.mutate, action);
        let permit = match self.acquire_operation_slot(policy.priority_stop) {
            Ok(permit) => permit,
            Err(error) => return Ok(error_response(&name, &id, start, "NO_EFFECT", error)),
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
        let mutate = policy.mutate;
        let needs_desktop_lock = policy.desktop_lock;
        let backend_name = match action {
            Some("start") => "record_start",
            Some("status") => "record_status",
            Some("stop") => "record_stop",
            Some("frame") => "record_frame",
            Some("delete") => "record_delete",
            _ => name.as_str(),
        }
        .to_string();
        let mut args = args;
        if matches!(domain, Domain::Recording) {
            args.as_object_mut()
                .expect("validated object")
                .remove("action");
        }
        let n = backend_name;
        let flag = Arc::clone(&cancel);
        // Keep the operation and lock alive until all backend work completes, even
        // if the transport caller times out. Never replay an uncertain mutation.
        let task = tokio::spawn(async move {
            let _permit = permit;
            let _guard = guard;
            let _lock = if needs_desktop_lock {
                Some(mutation_lock()?)
            } else {
                None
            };
            if flag.load(Ordering::Acquire) {
                return Err(ToolError::new(
                    "cancelled",
                    "Operation cancelled before dispatch",
                ));
            }
            crate::domain::with_cancellation(flag, async move {
                match domain {
                    Domain::Desktop => crate::desktop::call(&n, args).await,
                    Domain::Input => crate::input::call(&n, args).await,
                    Domain::Accessibility => crate::accessibility::call(&n, args).await,
                    Domain::Recording => crate::recording::call(&n, args).await,
                    Domain::Core => unreachable!(),
                }
            })
            .await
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
                // A timed out caller requests cooperation but never drops the
                // detached task's lease, lock or mandatory input cleanup.
                cancel.store(true, Ordering::Release);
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
            obj.insert("transport".into(), json!({"mode":if self.legacy_http {"private_http_exclusive"} else {"stdio"},"max_encoded_response_bytes":crate::http::MAX_ENCODED_RESPONSE,"max_image_bytes":5*1024*1024,"max_video_bytes":7*1024*1024}));
            obj.insert("cancellation".into(), json!({"queued":"cancel_before_dispatch","in_flight":"cooperative_checkpoints_only_native_calls_not_interrupted","timeout":"effect_unknown_lock_retained_until_backend_returns"}));
            obj.insert("scroll".into(), json!({"vertical":"conditional; verified on eligible synthetic fixture","horizontal":"unsupported_no_effect"}));
            obj.insert("recording".into(), json!({"request_only":true,"window_scope":true,"max_duration_seconds":150,"max_fps":5,"max_video_bytes":7*1024*1024,"audio":false,"continuous":false,"region_supported":false,"transport":"session MP4 resource; timestamped frame fallback","availability":"conditional; see recording start result","start_acknowledgement":"unverified_until_status_completed","stop_priority":"reserved_slot_no_desktop_lock"}));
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
        assert_eq!(entries.len(), 30);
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
        assert_eq!(list.resources.len(), 11);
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
        assert_eq!(catalog().len(), 30);
    }
    #[test]
    fn recording_stop_keeps_reserved_capacity_without_desktop_lock() {
        let server = DesktopServer::new();
        let common: Vec<_> = (0..8)
            .map(|_| server.acquire_operation_slot(false).unwrap())
            .collect();
        assert_eq!(
            server.acquire_operation_slot(false).unwrap_err().code,
            "busy"
        );
        let stop = operation_policy(Domain::Recording, true, Some("stop"));
        assert!(stop.mutate && stop.priority_stop && !stop.desktop_lock);
        let stop_lease = server.acquire_operation_slot(stop.priority_stop).unwrap();
        assert_eq!(
            server.acquire_operation_slot(true).unwrap_err().code,
            "busy"
        );
        let delete = operation_policy(Domain::Recording, true, Some("delete"));
        assert!(delete.mutate && !delete.desktop_lock && !delete.priority_stop);
        let start = operation_policy(Domain::Recording, true, Some("start"));
        assert!(start.mutate && start.desktop_lock && !start.priority_stop);
        drop(stop_lease);
        assert!(server.acquire_operation_slot(true).is_ok());
        drop(common);
        assert!(server.acquire_operation_slot(false).is_ok());
    }
    #[test]
    fn video_resource_ids_are_exact_opaque_identifiers() {
        let id = "bc1d1623-47af-475a-bd11-0178ac07c281";
        assert_eq!(
            recording_resource_id(&format!("hyprland://recording/{id}")),
            Some(id)
        );
        for uri in [
            "file:///etc/passwd",
            "hyprland://recording/../test",
            "hyprland://recording/%2e%2e",
            "hyprland://recording/nonexistent",
            "hyprland://recording/bc1d1623-47af-475a-bd11-0178ac07c281?raw",
            "hyprland://recording/BC1D1623-47AF-475A-BD11-0178AC07C281",
        ] {
            assert!(recording_resource_id(uri).is_none());
        }
        let entry = catalog()
            .into_iter()
            .find(|e| e.tool.name == "recording")
            .unwrap();
        assert!((entry.validate)(
            &json!({"action":"start","window_id":"synthetic","duration_seconds":2,"fps":3,"confirm":true})
        ));
        assert!((entry.validate)(
            &json!({"action":"start","window_id":"synthetic","duration_seconds":2,"confirm":true})
        ));
        assert!(!(entry.validate)(
            &json!({"action":"start","window_id":"synthetic","duration_seconds":2,"fps":3,"confirm":true,"output_path":"/tmp/forbidden"})
        ));
        assert!((entry.validate)(
            &json!({"action":"status","recording_id":id})
        ));
        assert!(!(entry.validate)(
            &json!({"action":"status","recording_id":id,"confirm":true})
        ));
        assert!(!(entry.validate)(&json!({"recording_id":id})));
        assert!(!(entry.validate)(&json!({"action":"invent"})));
        assert_eq!(entry.tool.input_schema["type"], "object");
    }
    #[test]
    fn guide_tool_uses_exact_canonical_resource_bytes() {
        let entry = catalog()
            .into_iter()
            .find(|e| e.tool.name == "desktop_status")
            .unwrap();
        assert!((entry.validate)(&json!({})));
        for guide in GUIDES {
            let name = guide.uri.strip_prefix("hyprland://guide/").unwrap();
            assert!((entry.validate)(&json!({"guide":name})));
            let output = guide_tool_output(name).unwrap();
            let resource = serde_json::to_value(read_guide(guide.uri).unwrap().contents).unwrap();
            assert_eq!(output.data["state"], "NO_EFFECT");
            assert_eq!(output.data["uri"], resource[0]["uri"]);
            assert_eq!(output.data["text"], resource[0]["text"]);
            assert_eq!(output.data["mime_type"], resource[0]["mimeType"]);
            assert!(output.image.is_none());
        }
        for invalid in [
            "../overview",
            "unknown",
            "hyprland://guide/overview",
            "hyprland://recording/bc1d1623-47af-475a-bd11-0178ac07c281",
            "file:///etc/passwd",
        ] {
            assert!(!(entry.validate)(&json!({"guide":invalid})));
            assert!(guide_tool_output(invalid).is_err());
        }
        assert_eq!(catalog().len(), 30);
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
    fn cancellation_effect_receipts_are_conservative() {
        let before = error_response(
            "click",
            "integer:4",
            Instant::now(),
            error_state(true, "cancelled"),
            ToolError::new("cancelled", "No dispatch"),
        );
        let after = error_response(
            "drag",
            "integer:5",
            Instant::now(),
            error_state(true, "uncertain_effect"),
            ToolError::new("uncertain_effect", "Cancellation after possible dispatch"),
        );
        let CallToolResponse::Complete(before) = before else {
            panic!("expected complete")
        };
        let CallToolResponse::Complete(after) = after else {
            panic!("expected complete")
        };
        assert_eq!(before.structured_content.unwrap()["state"], "NO_EFFECT");
        assert_eq!(after.structured_content.unwrap()["state"], "UNKNOWN");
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
    fn tunnel_envelope_rejects_combined_oversized_payload() {
        let oversized = success_response(
            "capture",
            "integer:1",
            Instant::now(),
            false,
            ToolOutput::image(
                json!({"data":"x".repeat(1900*1024)}),
                vec![0; 5 * 1024 * 1024],
                "image/jpeg",
            ),
        );
        let CallToolResponse::Complete(result) = oversized else {
            panic!("expected complete")
        };
        assert_eq!(result.is_error, Some(true));
        let raw_too_large = success_response(
            "capture",
            "integer:2",
            Instant::now(),
            false,
            ToolOutput::image(json!({}), vec![0; 5 * 1024 * 1024 + 1], "image/jpeg"),
        );
        let CallToolResponse::Complete(result) = raw_too_large else {
            panic!("expected complete")
        };
        assert_eq!(result.is_error, Some(true));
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
