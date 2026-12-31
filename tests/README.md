# Independent end-to-end test

Run after the Rust build with MCP server installed/local notebook session:

    python3 tests/e2e_mcp.py --binary /tmp/hyprland-mcp-target/debug/hyprland-mcp

Only read-only inventory/protocol/negative validation by default. The 29 exact tool schemas and 10 static Markdown resource descriptors/read responses are tested, including rejected unknown, literal/encoded traversal and temporary local-file URIs. For CI without Hyprland, use `--contract-only` to test just the protocol/tools/resources and skip real inventory/effects. For explicitly approved desktop testing, with no concurrent human desktop interaction:

    python3 tests/e2e_mcp.py --binary /tmp/hyprland-mcp-target/debug/hyprland-mcp --desktop

The latter uses two dedicated synthetic GTK4 windows, each with a unique application ID; it validates actual recorded editor/button/tab/scroll events and captures only synthetic window buffers. Requires GTK4 PyGObject on the local session. Never logs screenshots, real app titles, or real window IDs. Uses no system settings, external network or package changes. Use optional --pointer only once the backend proves an eligible active window-only snapshot; it never captures a full monitor. Fixture windows are terminated in finally; original focus restoration is observed but never forces focus on another app. If the fixture loses focus during physical input the test aborts rather than retrying against a new surface.

PASS counts verified behavior, UNSUPPORTED is not PASS, NOT_TESTED denotes explicitly skipped coverage. Any FAIL exits 1. This is independent runtime evidence, not exhaustive coverage; tests now exercise floating window state, exact resize/move round trip, confirmed close, wait_for and temporary desktop-entry receipt (isolated XDG_DATA_HOME in the MCP child only); optional pointer includes right click and drag with fixture-event proof. No full-screen/region, focus workspace, fullscreen/maximized or cancellation coverage is claimed.
