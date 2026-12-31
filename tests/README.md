# Independent end-to-end test

Run after the Rust build with MCP server installed/local notebook session:

    python3 tests/e2e_mcp.py --binary /tmp/hyprland-mcp-target/debug/hyprland-mcp

Only read-only inventory/protocol/negative validation by default. The 30 exact tool schemas and 11 static Markdown resource descriptors/read responses are tested, including rejected unknown, literal/encoded traversal and temporary local-file URIs. For CI without Hyprland, use `--contract-only` to test just the protocol/tools/resources and skip real inventory/effects. For explicitly approved desktop testing, with no concurrent human desktop interaction:

    python3 tests/e2e_mcp.py --binary /tmp/hyprland-mcp-target/debug/hyprland-mcp --desktop

The latter uses two dedicated synthetic GTK4 windows, each with a unique application ID; it validates actual recorded editor/button/tab/scroll events and captures only synthetic window buffers. Requires GTK4 PyGObject on the local session. Never logs screenshots, real app titles, or real window IDs. Uses no system settings, external network or package changes. Use optional --pointer only once the backend proves an eligible active window-only snapshot; it never captures a full monitor. Fixture windows are terminated in finally; original focus restoration is observed but never forces focus on another app. If the fixture loses focus during physical input the test aborts rather than retrying against a new surface.

PASS counts verified behavior, UNSUPPORTED is not PASS, NOT_TESTED denotes explicitly skipped coverage. Any FAIL exits 1. This is independent runtime evidence, not exhaustive coverage; tests now exercise floating window state, exact resize/move round trip, confirmed close, wait_for and temporary desktop-entry receipt (isolated XDG_DATA_HOME in the MCP child only); optional pointer includes right click and drag with fixture-event proof. Main E2E also covers synthetic fullscreen/maximized state round trip, idempotent focus_workspace, and cancellation of an unknown operation; full-output/region capture and actual workspace switching are separate opt-in supplemental tests.

Wheel delivery uses a separate decorated, noninteractive minimal GTK fixture replicating the validated box/controller route. The complex fixture showed Wayland wheel delivery but no GTK callback with either Rust or the earlier C sender; no callback success is claimed for that fixture or arbitrary applications.

Supplemental (requires authorized desktop test, existing empty workspace; no new workspace is created):

    python3 -B tests/supplemental_mcp.py --binary /tmp/hyprland-mcp-target/debug/hyprland-mcp --desktop

For explicitly authorized full-output/region capture while an exact synthetic fullscreen window covers the sole unit-scale unrotated monitor, add `--allow-screen`. Only the JPEG/PNG headers are parsed; no pixels are retained or displayed. Optional `--horizontal-scroll` proves horizontal wheel is currently unsupported and produces neither cursor movement nor a fixture event. Restore the prior workspace only if user focus did not change; the test cleans up its own PIDs regardless.

Recording (explicitly authorized local synthetic target only; requires FFmpeg/ffprobe):

    python3 -B tests/recording_mcp.py --binary /tmp/hyprland-mcp-target/debug/hyprland-mcp --desktop --record-synthetic

The fixture changes visible colors/text while a 3-second 2-FPS silent clip is recorded. The test checks actual MP4 bytes and local ffprobe packet/duration metadata, no audio stream, different timestamp images, lifecycle and deletion/resource denial. It never saves the clip or frames outside the backend's temporary recording storage, plays audio, includes user-app surfaces, or exports content.

HTTP/tunnel transport contract (local ephemeral process, no desktop access or real credentials):

    python3 -B tests/http_mcp.py --binary /tmp/hyprland-mcp-target/debug/hyprland-mcp

Tests bearer, token file permissions, Host/Origin, session and protocol-version gates, exact endpoint and catalog, 256 KiB content-length/chunked input limits, concurrent JSON/SSE request correlation, 10,000,000-byte response envelope bounds, listener shutdown on DELETE, and denial of direct tailnet CLI addresses outside the local assigned Tailscale interface. Each run uses a disposable loopback port and random test token, and starts no persistent service or tunnel. Large real media output remains a separate authorization-dependent test; no media is captured here.
