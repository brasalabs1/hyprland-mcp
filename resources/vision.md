# Choose the cheapest useful observation
- Location/identity: list_windows/list_workspaces/list_monitors. Control by label: accessibility_tree. Visual check: capture_window {window_id,format:"jpeg"} (PNG when needed).
- Inactive window buffers may be stale. Do not infer a complete inactive workspace or current UI from one window.
- capture_screen {output_id,format,quality?,max_edge?} only with authorized screen scope. capture_region {snapshot_id,rect:{x,y,width,height},format?} accepts a fresh OUTPUT/REGION snapshot, not a window snapshot; rect uses absolute logical screen coordinates within that snapshot.
- Pointer input uses window-relative logical points. For screenshot pixel (px,py), global=(logical_rect.x+px*pixel_to_logical.sx, logical_rect.y+py*pixel_to_logical.sy); subtract target list_windows.at origin, round within bounds. For exact window capture this is equivalent to scaling pixel coordinates directly.
- Only pointer_eligible:true, exact active target, fresh snapshot (TTL 30s). Reobserve after movement/focus/geometry change; no overlapping target. Native pointer supports validated single unrotated unit-scale output.
- MCP returns image content. Text-only model: prefer accessibility; never dump base64 into prompt or save/forward images without authorization.
