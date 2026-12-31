# Workspaces and windows
- list_workspaces -> choose exact workspace_id -> focus_workspace -> list_workspaces or active_window verify expected workspace.
- list_windows with workspace or app filter -> choose exact window_id -> focus_window -> active_window confirms the target.
- move_window with explicit window_id/workspace_id -> re-list the window and verify destination. Do not move whatever happens to be focused.
- For resize, use resize_window with exact logical width/height and permitted floating target; re-list geometry. set_window_state only for requested supported state. 
- close_window only when user explicitly authorizes closing that exact window. Never dismiss a save prompt without user decision; verify disappearance with wait_for only after it was observed. 
- Invalidate old observations after layout/scale/workspace changes. Do not claim a background click can be delivered to an occluded window.
