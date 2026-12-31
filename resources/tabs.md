# Navigate tabs in a browser or tabbed app
A browser is an ordinary app; no DevTools setup.
1. Resolve exact window_id. accessibility_tree: look for actual roles "page tab list" / "page tab", names and selected state. Distinguish the uniquely authorized tab.
2. Prefer a unique action on that tab node. On a selectable tab-list parent, activate_element with selection_index only when its original zero-based direct-child index is independently known. The flattened tree can omit nodes and does not guarantee child-index mapping; do not guess from order/depth. Verify selected state in a fresh tree.
3. If unsupported and foreground control is authorized, focus_window, capture_window; verify pointer_eligible and click the exact header. Inspect selected tab/title (list_windows include_title:true if needed).
4. New/close tab: semantic or verified visible control first; keyboard shortcut only for authorized exact target, allow_submit:true when required. Preserve other tabs. Stop if an unexpected dialog appears.
