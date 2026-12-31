# Security scope

This server operates a caller-authorized, existing local Hyprland session. It
is not a remote administration daemon. No network listener, shell execution
tool, package mutation or automatic desktop observation is provided. Use only
with trusted local MCP clients and explicitly authorize the desired app,
window, screen or action. An MCP connection alone does not grant a new scope.

Foreground actions share the user's real focus and pointer. Even with the
cooperative per-session lock, human input or another program may race; use
fresh observations, reject mismatches and do not blindly retry uncertain
effects. Backend acknowledgements are not proof of UI effect. After a transport
disconnect, the process gives native work a two-second runtime shutdown period;
subsequent clients must rediscover targets and treat prior mutations as unknown.

No logs contain tool arguments, text or images. Images are returned on demand
only. Do not call tools to obtain credentials, secret fields or unrelated
window content. Never expose the native helpers or MCP child to an untrusted
remote service. Cancellation is request-only for in-flight work; a queued request can be
cancelled before dispatch. Timeout does not release the lock/operation lease
until backend completion. Native input cleanup runs on normal completion and
is best-effort on process/disconnect shutdown; it cannot guarantee release if
the compositor or process has failed. When a backend operation may have been
delivered, treat its effect as unknown and reobserve before any further action.

Incoming newline-delimited JSON-RPC is capped at 256 KiB before parsing;
serialized tool arguments are separately capped at 64 KiB. An oversized frame
with an ID outside the retained header may be discarded without a correlated
error; do not send oversized requests or assume lack of a reply implies execution. Output metadata
and images have independent bounds. The read-only `hyprland://guide/` resources
are statically embedded, exact URI matches; they never read local files or
execute procedures on behalf of the caller.

Report defects privately to the repository owner. Do not attach private
screenshots, keystrokes, tokens, or credentials to bug reports.
