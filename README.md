# hyprland-mcp

Native Rust computer-use backend for authorized control of the principal Hyprland desktop. Arch Linux first, model-independent, local MCP transport.

See [SPECS.md](SPECS.md) for design, contracts, validation and acceptance. Implementation is developed as a single draft PR; a green CI does not alone establish runtime compatibility.

## Quick start

Requires Rust 1.89+, an ordinary local Wayland session running supported Hyprland
(0.56.x for mutation), and the native helpers for each enabled capability.
`desktop_status` exposes backend availability; unavailable prerequisites fail
closed rather than silently switching to unrelated devices. See [SPECS.md](SPECS.md)
for supported and unvalidated capabilities. No privileged daemon is required.

```bash
cargo build --locked
```

Configure a trusted MCP client to spawn the binary locally via stdio. For example
(substitute your own absolute checkout path; this is a common MCP client format):

```json
{
  "mcpServers": {
    "hyprland": {
      "command": "/absolute/path/to/hyprland-mcp/target/debug/hyprland-mcp",
      "args": []
    }
  }
}
```

The child must inherit the user's running Wayland/Hyprland session environment.
Do not expose it through an untrusted remote service. Start with `desktop_status`
and `list_windows`; use observed IDs, authorize each intended target/action, and
read `hyprland://guide/overview` for procedures. Eleven static Markdown resources
provide reusable recipes for the 30 tools; reading them performs no desktop
operation. Clients that do not expose MCP resources directly can call
`desktop_status({"guide":"overview"})` or another registered guide name, which
returns the identical Markdown without touching the desktop. A tool receipt states `NO_EFFECT`, `APPLIED_VERIFIED`,
`APPLIED_UNVERIFIED`, or `UNKNOWN`. The common envelope has a typed schema; its
operation-specific `result` remains generic JSON. A backend acknowledgment is
not proof that an application changed. Verify the result before proceeding.

## Validation

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
python3 tests/accessibility_identity.py
python3 tests/e2e_mcp.py --binary target/debug/hyprland-mcp --contract-only
```

The contract-only test does not require a desktop. Runtime tests are separate:

```bash
# Read-only inventory and protocol tests on an authorized local session:
python3 tests/e2e_mcp.py --binary target/debug/hyprland-mcp
# Explicitly approved, synthetic GTK test windows; do not use the mouse/keyboard concurrently:
python3 tests/e2e_mcp.py --binary target/debug/hyprland-mcp --desktop
```

Optional `--pointer` is restricted to a verified synthetic window observation.
See [tests/README.md](tests/README.md) for fixture requirements and interpretation
of PASS, UNSUPPORTED, and NOT_TESTED. These checks do not establish every tool
works on every application, compositor version, or Linux distribution.

## Limits

Foreground input shares the actual user's mouse and keyboard. Vertical scroll is supported; horizontal scroll is rejected
before any input because its effect has not been established. Target identity,
lock and fresh observations reduce races but do not eliminate them. Background
capture is per-window where supported; it is not a promise of full inactive
workspace capture or invisible pointer input. Accessibility is conditional on
an exposed AT-SPI tree and a verified target; it is not a browser-specific API.
Chromium/Brave can be started without an AT-SPI application root, in which case
guarded typing fails closed. A disposable Brave profile was independently
validated in the normal graphical session with
`GTK_MODULES=atk-bridge NO_AT_BRIDGE=0 ACCESSIBILITY_ENABLED=1` and
`--force-renderer-accessibility=complete`: public text reached the fixture,
while password input was refused. These options were tested together, not
individually. Do not change or restart an existing browser without the owner’s
explicit approval. The regular browser profile is not modified by this MCP.
Packages are read-only. There is no arbitrary shell, default network listener, package
installer, credential extraction or automatic procedure execution. Explicitly
confirmed, bounded silent window recordings are available through a current-session
MP4 resource via `recording` with start/status/stop/frame/delete actions when the optional encoder and capture backend are supported; video
clients can read the resource and other clients can request a timestamped image.
No background surveillance or audio capture, arbitrary storage paths, or unbounded
recordings. The current backend rejects recording region requests. Start is an
unverified acceptance receipt; a clip is available only after status confirms
completion. Stop uses separate reserved capacity and does not wait for the shared
desktop mutation lock. Delete is likewise independent of that lock, and only a
finished clip can be deleted. Microphone capture is a future possibility requiring
separate explicit authorization and design; it is not implemented or enabled.

Cancellation is cooperative: it can prevent dispatch or stop supported async
loops at checkpoints before additional events. It cannot interrupt every native
call or retract an event already delivered. A caller timeout does not release the cooperative lock while the backend is still
running. Normal completion performs native input cleanup; disconnect shutdown is
best-effort and may leave effects unknown. Reobserve rather than blindly retry.
See [SECURITY.md](SECURITY.md).

### Context overhead

A measured compact `tools/list` response for the earlier 29-tool baseline was 26,569 characters:
12,112 for names/descriptions/input schemas and 12,934 for repeated receipt
output schemas (remaining metadata/framing: 1,523). A rough four-character-per-
token heuristic gives about 6.6k tokens for the full list, or 3.0k when a client
sends just the input-side definitions. This is an estimate, not a tokenizer
measurement or billing promise. Actual count depends on model/tokenizer, client
formatting, which schemas it supplies, and cache behavior. Resources are exposed
as URI descriptors; fetch only the relevant guide rather than placing every
recipe in model context. Captures incur separate model-specific image costs.

## Optional private Streamable HTTP transport

Stdio remains the default. For one trusted MCP client on this computer or a
separately configured private tailnet proxy, use the explicit HTTP mode:

```bash
# The credential file must already exist, be owned by your user, and mode 0600
# (or 0400). Generate a unique random 32+ byte token outside this process.
hyprland-mcp --http --port 8765 --token-file /absolute/path/to/private-token
```

The endpoint is `http://127.0.0.1:8765/mcp`. There is no configurable public bind
address, automatic tunnel, or server-side TLS. An explicit verified tailnet-only
interface bind is described below. Every request requires the
`Authorization: Bearer <token>` header; do not put credentials in URLs or logs.
A private HTTPS reverse proxy must forward this header and preserve one exact
allowed Host. For an explicitly approved Tailscale Serve endpoint, configure
`--proxy-host notebook.example.ts.net` to allow that exact authority and its
HTTPS Origin; no wildcard, arbitrary internet host, Funnel or public exposure.
An absent Origin is accepted for native clients, but any present Origin must
match the explicit allowlist. Set Tailscale access rules separately.

For direct private Tailscale native-client access, without enabling the HTTPS
certificate/Funnel feature, launch a **separate** explicit instance:

```bash
hyprland-mcp --http --tailnet-ip 100.x.y.z --port 18788 \
  --token-file /absolute/path/to/separate-private-token \
  --proxy-host device.example.ts.net:18788
```

Replace the IP with the exact IPv4 currently assigned to the host's active
`tailscale0` interface. The server also requires successful `SO_BINDTODEVICE`
to `tailscale0`; it rejects wildcard, public, LAN or mismatched addresses and
never falls back to an unscoped socket. The IP itself and port are accepted as
Host; optional MagicDNS `--proxy-host` must include the exact same port. All
present browser Origins are rejected in direct mode. Use an authorized native
MCP client over Tailscale's encrypted private network with Bearer auth; the
HTTP listener itself uses no TLS. Do not advertise routes or expose it publicly.
Tailscale ACLs, service supervision and token management are separately managed
by the operator; this binary changes none of those settings. Distinct transports
may run distinct exclusive processes; the local desktop mutation lock remains
shared across them.

The transport uses official MCP Streamable HTTP, with one exclusive legacy
session per process. Initialize with 2025-03-26, 2025-06-18 or 2025-11-25;
use the returned `Mcp-Session-Id` and matching `MCP-Protocol-Version` on every
subsequent POST/DELETE (including notifications). POST can return finite SSE.
Standalone GET event streaming is unavailable (405). A second initialize,
unknown session, unapproved Host/Origin, absent/invalid credential, and oversized
messages are rejected before desktop dispatch. The same authenticated session
can reconnect using its ID; DELETE ends the server. Active sessions expire after
five minutes without admitted requests, or failed initialization times out
without identity reuse. Restart the process for a fresh exclusive session; do
not share the bearer or session ID among unrelated clients. An explicitly
managed private supervisor may restart it after clean expiry, but this project
does not install or activate such services or proxies by itself.

Both transports cap incoming frames at 256 KiB, encoded MCP responses below
10,000,000 bytes (including the HTTP response body), raw JPEG/PNG at 5 MiB and
raw MP4 at 7 MiB. Larger data is rejected, not silently truncated. No clipping
or recording is exported to a remote audience without explicit authorization.

## License

The original source code is released under the [MIT License](LICENSE). External dependencies and system tools retain their respective licenses.
