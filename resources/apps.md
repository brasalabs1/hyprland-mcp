# Find, open and focus a program
- Call list_apps with a query such as "terminal"; compare exact desktop entry IDs. Never infer executable path or shell command from the name.
- If launching was requested, call launch_app with the returned exact application ID. A returned launch-accepted receipt alone does not mean a window exists.
- Call wait_for with an applicable observed condition, or list_windows filtered by application; if a new window appears, inspect its window_id. Be aware applications may reuse an existing window.
- If focus was requested, focus_window {window_id}. Check active_window after action.
- If the app should stay in the background, do not focus it automatically. Capture the target window or query its accessibility tree.
- If ambiguous, present the candidates; avoid activating the wrong window. No bulk launch, hidden process or raw shell.
