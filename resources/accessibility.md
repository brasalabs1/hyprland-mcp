# Semantic interaction without pixel guessing
- accessibility_tree with exact window_id, bounded depth/node limit -> select a unique element from roles, labels, and supported actions. Values from sensitive fields are not exposed.
- To activate a button, use activate_element with window_id, observation_id, node_id and action index explicitly returned by the latest tree. 
- To fill non-secret editable field, set_element_text with exact observed node and authorized value. Verify by observing the target or a safe result. Do not pull unrelated field details.
- For a tab-list node that exposes Selection, select the intended child index from that exact observation only. Verify selected node with a fresh tree. If action or child list reordered, stop and reobserve; do not reuse stale indices.
- When app accessibility is unavailable, use a fresh visual observation in the correct scope; never automatically enable system settings.
