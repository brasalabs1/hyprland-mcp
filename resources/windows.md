# Workspaces and windows
- list_workspaces -> existing positive workspace_id -> focus_workspace {workspace_id}; verify active workspace.
- list_windows {workspace_id?,app?,include_title?} -> exact window_id -> focus_window {window_id}; verify active_window.
- move_window {window_id,workspace_id}; re-list target and verify destination. Do not move whatever happens to be focused.
- resize_window {window_id,width,height} is for floating windows only; dimensions are logical. set_window_state {window_id,floating|fullscreen|maximized:true/false}: supply exactly one state flag. Re-list size/state.
- close_window {window_id,confirm:true} only with authorization for that exact target; never dismiss a save prompt. Verify with wait_for {window_id,predicate:"closed",timeout_ms:2000} on a previously observed window.
- Layout/scale/workspace changes invalidate old observations. Do not infer background pointer delivery to hidden or occluded windows.
