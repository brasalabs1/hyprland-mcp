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
read `hyprland://guide/overview` for procedures. Ten static Markdown resources
provide reusable recipes for the 29 tools; reading them performs no desktop
operation. A tool receipt states `NO_EFFECT`, `APPLIED_VERIFIED`,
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

Foreground input shares the actual user's mouse and keyboard. Target identity,
lock and fresh observations reduce races but do not eliminate them. Background
capture is per-window where supported; it is not a promise of full inactive
workspace capture or invisible pointer input. Accessibility is conditional on
an exposed AT-SPI tree and a verified target; it is not a browser-specific API.
Packages are read-only. There is no arbitrary shell, network listener, package
installer, credential extraction or automatic procedure execution.

Cancellation is a request, not a guarantee of interruption: before dispatch it
can prevent execution; after dispatch the effect may already be delivered. A
caller timeout does not release the cooperative lock while the backend is still
running. Normal completion performs native input cleanup; disconnect shutdown is
best-effort and may leave effects unknown. Reobserve rather than blindly retry.
See [SECURITY.md](SECURITY.md).

### Context overhead

A measured compact `tools/list` response for the 29 tools was 26,569 characters:
12,112 for names/descriptions/input schemas and 12,934 for repeated receipt
output schemas (remaining metadata/framing: 1,523). A rough four-character-per-
token heuristic gives about 6.6k tokens for the full list, or 3.0k when a client
sends just the input-side definitions. This is an estimate, not a tokenizer
measurement or billing promise. Actual count depends on model/tokenizer, client
formatting, which schemas it supplies, and cache behavior. Resources are exposed
as URI descriptors; fetch only the relevant guide rather than placing every
recipe in model context. Captures incur separate model-specific image costs.
