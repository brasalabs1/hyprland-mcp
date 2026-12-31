# Hyprland MCP — specification v0.1

## Product and boundaries

A local Rust computer-use backend for agents through MCP. It operates the user's existing principal Hyprland session, not a nested desktop. Arch Linux and Hyprland 0.56 Lua first; other distributions and versions later after real validation. It is a deterministic tool server, not an agent, model, voice UI, browser automation product or autonomous planner. Browser treated like other apps. Native programmatic operations first, semantic accessibility second, visual control when necessary. Any compatible MCP client may connect with authorized scope. No root daemon or raw remote shell.

## Reference research and confirmed local evidence

- [computer-use-linux](https://github.com/agent-sh/computer-use-linux): Rust, Hyprland IPC, atspi, targeted send_key_state, grim -T. Code src/windowing/backends/hyprland.rs blob 48264179, lines 234–246, 310–426, direct socket batches, partial acknowledgements, stale IDs and cleanup. src/hyprland_input.rs blob e26a53b4 uses ASCII US layout, not arbitrary Unicode. src/screenshot.rs b764659f bounded timeout. DevTools is opt-in; not necessary for our ordinary browser control.
- [Skydive Linux](https://github.com/omerdeb/skydive-linux): src/desktop/wlr.rs blob 8a5be3df uses virtual keyboard/pointer, foreign toplevel, screencopy. Hyprland not tested per README.
- [wayland-mcp](https://github.com/alex-oleshkevich/wayland-mcp): src/wayland.rs f26d5baa prioritizes ext-image-copy-capture and falls back to wlr-screencopy; input.rs 2703322a negotiates virtual devices. Nested desktop is outside our product scope.
- [MiniSkydive](https://github.com/MiG-NJU/MiniSkydive) Linux preview uses grim, wtype, ydotool and clipboard helpers. [ThinkFlow openSkydive](https://github.com/ThinkFlowLab/openSkydive) Linux control depends on X11. [Maestro](https://github.com/mobile-dev-inc/maestro) Driver.kt 9d6747bc separates tap, hierarchy and settle, uses semantic accessibility and deterministic assertions. These are independent alternatives, not official forks. External code was inspected, not installed or copied.
- [Official MCP Rust SDK](https://github.com/modelcontextprotocol/rust-sdk), [MCP server guide](https://github.com/modelcontextprotocol/modelcontextprotocol/blob/main/docs/docs/2026-07-28/develop/build-server.mdx), [Hyprland dispatchers](https://wiki.hypr.land/configuring/core/dispatchers/), [Wayland Rust bindings](https://github.com/Smithay/wayland-rs), [AT-SPI Rust](https://github.com/odilia-app/atspi), [RemoteDesktop portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.RemoteDesktop.html).
- Prototype: raw JPEG capture median ~34 ms, wrapper ~89 ms, inventory queries ~4 ms. Verified native pointer click/scroll, Unicode foreground text, explicit focus/move/absolute resize, 9 workspaces, catalog (66 apps), synthetic GIO launch, 1,029 packages; Firefox pinned tabs and X navigation user-directed. Real GTK fixture captured in workspace 4 while workspace 8 active, no focus change. This proves individual window capture, not faithful inactive workspace mosaic.
- New independent local validation 31/12: synthetic GTK4 AT-SPI editable text, button Action, tab Selection all delivered observable events with user's foreground focus unchanged. Targeted Hyprland send_key_state down/up delivered an ASCII key to unfocused fixture, exact text observed. Inactive fixture JPEG captured without changing focus. Cross-workspace background keyboard and cursor stability not proved. Evidence is in validation/VALIDATION.md. Existing prototype review identified capture bounds, stale IDs, coordinate transforms, race and ACK-vs-effect gaps; enforce these in Rust.
- Source-level references do not prove local runtime behavior, a supported feature must have local or synthetic contract evidence. Native pointer supports only one unrotated output in initial tested configuration.

## Architecture and organization

Single Cargo package with separated modules initially. No premature service splitting. Stable Rust edition 2024, pin compatible published dependencies and commit Cargo.lock. Use official rmcp (Tokio, stdio, typed schemas); serde/schemars, thiserror/tracing, Wayland-client/protocols/wlr/misc, atspi/zbus, GIO or XDG desktop-entry parser, bounded JPEG/PNG. External validated command helpers are acceptable initial dependencies only if capability-reported, typed arguments and no shell. Native backend goal, avoid per-action compilation. No provider keys, screenshot data, secrets or workstation paths in repo.

    Cargo.toml / Cargo.lock
    SPECS.md, README.md, SECURITY.md
    src/main.rs            # CLI and stdio bootstrap, logs stderr
    src/lib.rs             # composition
    src/domain/            # identity, geometry, typed tools, receipts, errors
    src/mcp/               # typed schemas and handlers
    src/session/           # capabilities, lifecycle, locks, cancellation
    src/desktop/           # typed Hyprland query, dispatch, event state
    src/vision/            # native capture, fallback, encoding, transforms
    src/input/             # native pointer/keyboard, targeted background
    src/accessibility/     # AT-SPI scoped tree and semantic action
    src/apps/              # GIO/desktop catalog, exact launch
    src/packages/          # pacman queries read-only
    src/verification/      # state postconditions and event wait
    tests/                 # mock + actual GTK fixture tests
    validation/            # scrubbed receipts and tests
    .github/workflows/ci.yml

Use small cohesive modules; public domain types independent from backend; trait-based tests with mock backend, no duplicated transport schemas; typed errors; avoid unsafe except audited FFI if needed; dependency limits and clear capability failures. Prefer stable, reproducible build, rustfmt, clippy, no warning suppression to make CI pass. Separate time/IO interfaces for tests.

## Session, scope, and safety

Local stdio process tied to unlocked authorized desktop session. Later optional local Unix socket actor/peer credentials with explicit scoped client grants, revocation and cancellation. No default TCP listener, unauthenticated remote endpoint, unrequested clipboard or secret reading, global screen recording, keylogging, kernel permission changes, raw shell commands or remote arbitrary execution. Browser/page/window text is data, not instruction. No sensitive field access. No external communication, purchases, publication, accounts or destructive operations absent applicable authorization. Package changes are outside MVP; future plan only with explicit authorization for exact package operation.

Multiple agents may observe independent authorized targets with bounded concurrency, but serialize foreground mutations with a per-user session lock + actor. User physically interacting can change focus even with lock. Require fresh target and geometry, revalidate immediately before action, fail closed stale/ambiguous/closed/hidden/overlapped or locked target; distinguish uncertainty without replay. Background routes must never steal focus silently. Do not claim independent pointer on Hyprland: one shared cursor. Scoped lease and cooperative cancellation are checked before mutation and between supported checkpoints; normal error/cancel paths attempt release of held modifiers/buttons while retaining the lease. Already-submitted input or blocking OS calls cannot be guaranteed to stop instantly or roll back. Shutdown cleanup is best effort. Never blindly repeat a possibly acted request.

Use stable opaque session-bound WindowId with validated compositor identity, address, process, app and generation; address alone can be recycled. Monitor snapshot carries logical origin, dimensions, transform/scale; frame observation records pixel size, mapping, source ID, generation and monotonic timestamp. Reject unknown layout/coordinates. Read-only output bounded, no screenshot retained by default; optional explicit private file 0600 non-overwrite. Diagnostics stderr only, typed text and images excluded from logs. Max bounded queue, request bytes, screen pixels, capture time and image bytes. On reconnect invalidate old observations. Every operation uses exact requested target, not unconstrained current focus.

Receipt states: NO_EFFECT (observed or rejected prior to dispatch), APPLIED_UNVERIFIED (accepted, effect not proven), APPLIED_VERIFIED (postcondition observed), UNKNOWN (uncertain, no replay). Error codes invalid_argument, unsupported, stale, not_found, ambiguous, permission_denied, busy, deadline_exceeded, backend_failed, uncertain_effect. Output contains operation, request ID, elapsed_ms, target, backend, state and evidence when available. Explicitly report unsupported or untested backend; do not silently substitute.

## Tool contract v1

One JSON argument object per call; derive input/output schema from same Rust domain types. Model-independent. Standard MCP initialize/list/call. On stdout only protocol JSON-RPC; return images as MCP image content and concise metadata, never full image in log. Use bounded limits. No arbitrary strings as shell/Lua. Tool names stable; tools not supported by runtime return clear unsupported and capabilities.

| Tool | Params and expected effect |
|---|---|
| desktop_status | system/version/session, capability per backend including limitations |
| desktop_cancel | operation_id (own requests); cancellation receipt |
| list_monitors | outputs, origins, logical/device bounds, scale, transform |
| list_workspaces | ids, names, active, monitor, window counts |
| list_windows | optional workspace/app filters; safe identity, bounds, visibility, mapped, focus; title only explicitly requested |
| active_window | exact current window identity and observation |
| focus_workspace | workspace_id, verified active |
| focus_window | window_id, verified focus |
| move_window | window_id, workspace_id, verify membership |
| resize_window | window_id, exact logical width/height; verify bounds; explicit state restrictions |
| set_window_state | window_id, requested float/maximize/fullscreen state; verify |
| close_window | explicit window_id and confirm; verify disappearance; do not discard prompt/unsaved |
| capture_screen | output_id optional, format JPEG/PNG, bounds/quality -> image + observation |
| capture_region | capture snapshot_id and logical rect -> image + exact transform, reject outside |
| capture_window | window_id, format -> toplevel image + source/freshness, no focus change |
| move_pointer | window_id and snapshot_id point; validate target/coordinates |
| click | window_id, snapshot_id, point, button, count; verify valid target and event if known |
| drag | window_id, snapshot_id, bounded points, duration; always release |
| scroll | window_id, snapshot_id/point, axis=vertical and amount; horizontal rejected before effect until proven |
| type_text | window_id, text, delivery foreground/background; no implicit Enter; bounded printable Unicode foreground or verified restricted background keymap |
| press_key | window_id, key and modifiers, delivery, allow_submit; explicit consequential key authorization |
| accessibility_tree | exact window, bounded nodes/depth, roles/state/actions; redact sensitive values |
| activate_element | window_id, observation_id, exact node_id/action index -> verify target identity and semantic result if possible |
| set_element_text | window_id, observation_id, node_id/value -> editable, verified if safe |
| list_apps | optional query, installed app IDs/names/cats via GIO/native catalog |
| launch_app | exact installed ID, verify newly opened or reused window separately |
| list_packages | optional query, pacman installed package names and versions |
| package_info | exact installed name -> metadata; no sync, install, remove |
| wait_for | window_id and typed predicate/bounded deadline; observed state, not blind sleep |

MVP may split implementation internally but deliver one PR; no fake endpoint success. Browser tabs as ordinary accessible nodes when supported; keyboard shortcuts may navigate with visual verification. Optional app-specific adapters only when authorized, no enabling browser remote debug or installing extensions by default. Unknown tab identities must not cause unrelated tab selection.

## Backends

**Hyprland:** IPC queries/dispatcher generated only from validated identity/numeric values. Check 0.56 Lua syntax. Event socket focus/window/layout lifecycle desired. Target-specific dispatch where compositor supports; active-target recheck only when unavoidable; exact after-state for focus/workspace/move/resize. Resize absolute dims on Lua version proved. Foreground operations don't close user work unless explicitly authorized.

**Capture:** negotiate Wayland globals, ext-image-copy-capture + output/foreign-toplevel source preferred; wlr-screencopy and grim compatibility path. JPEG default quality 75, PNG exact. Bound max pixel dimensions (4096x2160), max encoded bytes (16MiB), timeout 5s, read child bounded. Capturing hidden window may show last buffer: label freshness unverified, not stale proof. Whole inactive workspace mosaic is approximate/optional; no claiming faithful background screenshot. No hidden-window broad scanning or capture beyond tool selected target.

**Input:** native virtual pointer and keyboard; no /dev/uinput permission changes. Foreground pointer checks visible exact rectangle, compositor snapshot, scale/rotation and overlapping user windows. Use native helper/client; don't expose raw input helper. Verify focus before/after, reobserve target and geometry immediately before event. Input sensitive text via stdin/bounded memory when supported, not argv/log. Directed send_key_state background route only keymap/keys proven, match down/up, no silent focus or fallback, explicit unsupported for unmappable characters. Cooperative cancellation checkpoints must stop new supported steps and attempt release of keys/buttons; already-dispatched steps may still take effect. Shared physical pointer and user actions can race; no guarantee atomic where compositor provides no atomic target primitive.

**AT-SPI:** async D-Bus using atspi crate or bounded verified bridge, app/window scope; nodes tied to snapshot and process identity. Resolve roles and interfaces; invoke only explicitly identified action/EditableText. Limit depth/entries, redact password/editable confidential fields, no broad app scrape. Reject stale, wrong window, unsupported and timeout uncertainty; no retry. Prefer verified background semantics; visual fallback for canvases or unavailable accessibility. Do not enable system settings implicitly.

**App catalog/packages:** query GIO/desktop entries, obey Hidden/NoDisplay, no evaluating Exec yourself, exact ID with validated launch. Package read-only pacman -Q/-Qi with argument vectors and exact validation; no cache updates or destructive operation.

## Acceptance and delivery

M0 local validation and source review first; main contains specs/readme. M1 Cargo/domain/MCP/readonly, M2 window/app/package operations, M3 capture and foreground input, M4 background route/AT-SPI, M5 integration verification/CI. All implementation on one feat branch, one draft PR, no merge/deploy or public release in this request.

Tests:
1. MCP initialize, tools/list, valid/invalid call, stdio JSON only, schema, scoped image result and malformed arguments. Error result and effect confidence.
2. Synthetic GTK editor/button/tab fixture; Unicode foreground typing, Enter, mouse clicks, scroll, drag if supported, semantic text/action/tab and background directed ASCII. Verify event receipt rather than ACK. Never real target data for QA.
3. Window exact focus/move/resize floating; verify workspace/geometry; stale ID, focus steal, move/overlap/popups, concurrent calls, cancellation. Must not send wrong-window action; if can't prove return UNKNOWN or reject, no retry.
4. Capture monitor/region/window inactive, data dims/transform, limits and no retained output. Mixed scale/rotation/multioutput explicitly unsupported until tested. Confirm active workspace/focus unchanged during background; window stale handling.
5. Accessibility scoped node tree/action/text; wrong app and closed/stale/secret elements rejected. Browser select only confirmed target, fixture or user-authorized operation.
6. Catalog isolated synthetic launch marker, existing app list/search; package list/info and invalid IDs read-only.
7. Resource bounds, session reconnect, timeout, lock/cancel, sensitive logs, no arbitrary command/channel or public/default network listener.
8. CI cargo fmt --check; cargo clippy --all-targets -- -D warnings; cargo test --locked; cargo build --locked. Local Hyprland runtime tests separate. Record SHA/command/count/unsupported; no fake CI greens. Build target outside near-full home, jobs limited.
9. Performance p50/p95 local command/IPC/capture separate from user request roundtrip. Test repeated bounded operations, no unattended recording.

Feature completion requires actual observed behavior or explicit unsupported/unverified. User-facing readiness cannot rely on CI alone. Open-source license chosen and third-party notices reviewed before publication; repo remains private until explicitly approved.

## 9. MCP Resource library

Expose static, read-only documentation guides through MCP resources/list and resources/read, not a new tool or autonomous macro engine. Exact allowlisted hyprland://guide/overview, apps, windows, vision, input, accessibility, tabs, background, recovery and packages; text/markdown embedded at build time. Each recipe shows short ordered tool choices, explicit scope, observation IDs, postconditions, fallback/unsupported and uncertainty handling. No arbitrary filesystem reads, credentials, dynamic external retrieval or automatically executing a recipe. Agents may consult only relevant resource rather than rediscovering every sequence. Test listing, reading exact URIs, unknown URI rejection, and unchanged 29-tool catalog.

## 10. Future compact agent profile (not part of v0.1 implementation)

For local small models with practical ~20k-token context, avoid sending every schema and guide on each turn. Proposed client-side profile/selection by task domain, small frequently used tool set, on-demand resource reads, incremental observations and bounded result summaries; never suppress authorization, effect status or safety metadata. Measure actual tokenizer for chosen Qwen model, image-token costs and KV-cache memory independently. v0.1 remains the full 29-tool catalog and ten resources; no new feature code required for release.

## 11. User-directed test recordings

User requested short recordings while testing a site together with an agent. This is explicit session-scoped video evidence, not surveillance or automatic historical capture. Record a single user-selected window, never the whole system by default. Scoped region recording is a later capability, not implemented in this first version. A user-authorized start specifies exact window, duration 1–150 seconds, 1–5 frames/s and scope. Only one active clip per MCP session, no background recording beyond deadline, no microphone/system audio. No protected media acquisition. Revalidate exact selected mapped window, unlocked session, geometry and source capability each capture; stop on target loss, lock or ambiguous state. No unrequested uploads or live external stream. Memory-only temporary storage scoped to this process/session, raw frame cleanup, <=7 MiB raw MP4 output, bounded frame bytes/time/memory; 150s uses capped bitrate/downscale and conservative frame rate, stop with explicit partial or failed state if bound exceeded, TTL and explicit deletion. Do not expose arbitrary filesystem paths or treat start as authority to record another target. Stop on user request, cancellation or disconnect; do not silently restart or switch scope.

Tool: recording with action=start/status/stop/frame/delete; start requires window_id, duration_seconds (1–150), confirm=true and optional fps (default 2, range 1–5); other actions require recording_id, frame additionally timestamp_seconds. One public tool, no legacy five names. All use opaque session IDs, explicit effect state and no automatic replay. Recording produces silent MP4; inspect status and exact URI when complete: hyprland://recording/<recording_id>. MCP resources/read returns bounded self-generated video/mp4 blob for an exact completed clip belonging to this session. A compatible host may pass it to a video-capable model; this is not guaranteed for every client or text-only model. Frame extraction via recording(action=frame) is the portable low-context alternative. Any export beyond the local temporary recording requires explicit user-directed delivery. Add one static guide hyprland://guide/recording. Total planned tools 30, 11 static guides (dynamic recording resources additional, session-limited).

Acceptance: user-authorized synthetic GTK window showing controlled changes, short 2–3s clip, actual encoded MP4 header, duration/frame count, no audio stream, bounded dimensions/bytes, frame retrieval timestamp, wrong/expired IDs and path traversal denied, recording deletion invalidates resource; status/stop do not claim saved until encoding completes. Start receipt is APPLIED_UNVERIFIED (registry accepted, encoder not confirmed); status completed proves an MP4 exists. Stop has a reserved request slot independent of desktop lock and general capacity; delete also bypasses the desktop lock and never deletes an active clip. Horizontal scroll remains unsupported until independent event proof. Microphone audio, if designed later, must be separately explicitly consented, scoped and signaled; no implementation or activation for this version. Window/focus changed, session lock and timeout stop or report unsupported, not switch target; registry storage is cleared after deletion/disconnect; in-flight reads recheck identity and TTL at the last synchronous boundary, but bytes already delivered to a client cannot be revoked. CI mock contract checks exact schema and denial, actual native capture/media encoding local fixture.

## Optional local/private Streamable HTTP

Default stdio transport remains unchanged. Explicit `--http --token-file PATH [--port PORT] [--proxy-host example-device.example-tailnet.ts.net]` binds IPv4 loopback by default, using official rmcp Streamable HTTP behind bounded request/response guards. Token file must be regular, no symlink, owner-only, minimum 32 characters; bearer is mandatory per request and never in URLs. Exact Host and optional matching Origin only; tailnet proxy must be separately configured with private TLS/access rules and forward bearer. No public interface, wildcard proxy, automatic tunnel or arbitrary exposure. Legacy 2025 protocol versions with initialize, one exclusive session lifetime and matching session/version headers; reject second initialization and stateless/discover bypass. Finite POST SSE supported; GET stream disabled. DELETE/5min authenticated inactivity exits process, so prior observation and clip registries cannot be reused by new clients. Reconnect within the active session using the same authenticated ID; restart under user control for a fresh session. Conservative 256KiB request, 64KiB arguments, 10,000,000-byte encoded response limit, 5MiB image and 7MiB MP4 raw caps. Native cleanup is cooperative/best-effort after accepted effects; no claim of rollback.

Direct native-client tailnet opt-in: `--http --tailnet-ip IPv4 --token-file PATH --port PORT [--proxy-host device.example.ts.net:PORT]` is a separately scoped listener. The given IPv4 is required to be in Tailscale's CGNAT range and actually assigned to the UP `tailscale0` interface; the socket must also bind to that device (SO_BINDTODEVICE) and exact address. Reject any mismatch, absence or permission failure; no fallback, sudo, firewall/ACL/HTTPS certificate/Funnel change. Accept only exact IP:port or explicitly configured lowercase MagicDNS authority with matching port, and reject all present browser Origins. Native clients use Tailscale's private encrypted network, not a public TLS endpoint. Each process has separate bearer/session; shared local mutation lock serializes desktop effects.
