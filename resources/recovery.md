# Recover from timeout or changed desktop
- NO_EFFECT + stale ID: get fresh inventory/observation (30s TTL); don't reuse old coordinates/node IDs.
- APPLIED_UNVERIFIED or UNKNOWN: inspect only target. Timeout after dispatch may have effect. Never blindly retry click, send, close, typing or launch.
- desktop_cancel {operation_id:"integer:42"} for a request whose JSON-RPC ID was numeric 42; string ID "42" uses "string:42". Use actual in-flight ID (not a window/snapshot ID). Cancellation stops supported future steps; submitted native calls may finish. Wait for receipt/lease release; observe outcome.
- Recording stop is recording {action:"stop",recording_id}, not desktop_cancel on an already completed start.
- If compositor/session disconnects, reconnect via authorized transport and re-enumerate. Previous IDs invalid. Do not bypass a lock, escalate privileges or change system settings to force an action.
