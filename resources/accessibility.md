# Semantic interaction without pixel guessing
- accessibility_tree {window_id,max_depth?:1..16,max_nodes?:1..256}; start small (defaults 8/128). Tree is bounded and may be truncated. Editable/sensitive values are withheld, and array is traversal order, not child-index authority.
- Choose a unique enabled, visible, non-sensitive node. activate_element {window_id,observation_id,node_id,action_index} uses zero-based index of that node's actions array. Prefer an explicit unique semantic action.
- set_element_text {window_id,observation_id,node_id,value} requires editable non-sensitive node; value printable ≤4096 bytes. Verify result without exposing unrelated fields.
- Selection uses selection_index on a selectable parent only when exact original direct-child index is independently known; do not infer it from flattened/omitted/truncated nodes. Otherwise use a unique semantic action or authorized visual fallback.
- Observations expire in 30s and are consumed by mutation; get a fresh tree after every action. Do not reuse stale node/index. If unsupported, do not enable system settings implicitly.
