# Operate a window without stealing the user's focus
- Record active_window identity/workspace before starting. Resolve the explicitly requested inactive target with list_windows.
- capture_window for that target and/or accessibility_tree; an inactive stale frame must be treated as potentially old, not current UI.
- Use semantic activate_element or set_element_text only if matching actionable non-sensitive node, observation and capability exist. Targeted type_text/press_key with delivery "background" is limited to validated Hyprland/keymap and focus proof. Never silently refocus or send to active window.
- Verify target outcome using a new scoped observation and verify the user's active_window stays unchanged. If the operation needs actual mouse pointing, it cannot be guaranteed without disturbing foreground focus; request foreground scope or report unsupported.
