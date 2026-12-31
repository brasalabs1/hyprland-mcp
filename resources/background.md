# Operate a window without stealing the user's focus
- Record active_window identity/workspace. Get exact requested inactive window via list_windows; do not inspect unrelated targets.
- capture_window or accessibility_tree of that target. Hidden toplevel image may be stale; don't treat it as proof of current UI.
- Prefer a unique enabled, visible, non-sensitive semantic action or editable node (guide accessibility). Targeted press_key/type_text with delivery:"background" is limited to validated ASCII/keymap and unique safe focused-element proof in that target. Inactive targets without this proof return unsupported; never silently refocus or switch delivery.
- Verify target outcome with fresh scoped observation and original active_window unchanged. If mouse is needed, it is shared and requires authorized foreground focus; do not promise invisible/background pointer input.
