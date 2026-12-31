# Navigate tabs in a browser or tabbed app
A browser is an ordinary app; no DevTools setup or remote debugging required.
1. Resolve its exact window_id. Query accessibility_tree for page-tab-list and page-tab roles. Choose a unique label/state from the current actual tree.
2. If Selection is supported, call activate_element on the tab-list node using the observed selection index; verify selected child in a fresh tree. Background eligibility is explicit, not assumed.
3. If semantic selection fails or is unsupported, and the user authorizes foreground control, focus_window and capture_window; verify pointer eligibility and click the tab header using snapshot metadata. Check the title/tab selection visually.
4. New or close tab: use semantic buttons or verified visible control when possible; a keyboard shortcut is fallback only when exact authorized target remains valid. Preserve other tabs, no hidden opening or mass close. Verify result and stop if unexpected dialog.
