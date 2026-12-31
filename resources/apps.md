# Find, open and focus a program
- list_apps {query} -> exact application_id (desktop entry). Never infer a binary/shell command from a name.
- If authorized, launch_app {application_id}. ACK does not prove a window exists; the application may reuse one.
- Poll list_windows at a bounded interval. Filter by workspace_id or exact observed compositor app class (not application_id); include_title:true only when necessary to identify authorized target. After observing window_id, use wait_for with a relevant predicate (exists/visible/focused/closed), timeout_ms 1–4000. Do not wait for an unknown ID.
- If focusing was requested, focus_window {window_id}; verify active_window. Otherwise do not focus automatically.
- Use capture_window or accessibility_tree for a specific background target. If identification remains ambiguous, ask; no bulk launch, hidden process or raw shell.
