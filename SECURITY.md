# Security scope

This server operates a caller-authorized, existing local Hyprland session. It
defaults to stdio. An explicitly configured Streamable HTTP listener binds only
127.0.0.1 by default; an explicit verified interface-only tailnet IPv4 opt-in is also available. HTTP requires a private owner-only token file and strict Host/Origin
checks. No public listener, shell execution, package mutation or automatic
desktop observation is provided. Use only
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
remote service. Cancellation sets a request-scoped flag. A queued request can stop before
dispatch; supported async loops check the flag at boundaries, without cancelling
a native call already submitted. A timeout also requests cooperation. Timeout
does not release the lock/operation lease
until backend completion. Native input cleanup runs on normal completion and
is best-effort on process/disconnect shutdown; it cannot guarantee release if
the compositor or process has failed. When a backend operation may have been
delivered, treat its effect as unknown and reobserve before any further action.

Incoming newline-delimited JSON-RPC is capped at 256 KiB before parsing;
serialized tool arguments are separately capped at 64 KiB. An oversized frame
with an ID outside the retained header may be discarded without a correlated
error; do not send oversized requests or assume lack of a reply implies execution.
Output metadata and images have independent bounds. The read-only `hyprland://guide/` resources
are statically embedded, exact URI matches; they never read local files or
execute procedures on behalf of the caller. Recording resources use exact,
canonical opaque UUIDs in the in-memory registry of the current stdio process;
there is no generic path read or cross-session access. Recording requires an
explicit confirmed bounded window request, never includes audio, and exposes
at most 7 MiB of MP4 bytes per read. A separate single transfer permit bounds
concurrent base64 encoding of video responses. No continuous or automatic capture. Start acknowledgement does not prove that
any frame was saved. Stop uses a reserved request slot and bypasses the physical
desktop mutation lock; the flag is set before bounded synchronization with the
encoder. Delete modifies only the in-memory registry, not desktop focus. The
microphone is not accessed or enabled.

Report defects privately to the repository owner. Do not attach private
screenshots, keystrokes, tokens, or credentials to bug reports.

HTTP permits one authenticated legacy MCP session per process, never reuses
registries for another client, and exits on DELETE or idle expiration. A failed
initialization is not recycled. Every request requires Bearer authentication
and an exact session identifier/version after initialization; proxy authority
is an explicit tailnet .ts.net host and HTTPS Origin, never a wildcard. Proxy mode remains loopback-only. Direct tailnet opt-in requires an exact
assigned UP tailscale0 CGNAT IPv4 plus successful SO_BINDTODEVICE on the socket,
with no fallback. It rejects all present browser Origins, accepts only the
exact IP:port or optional exact .ts.net authority with matching port, and
requires Bearer authentication. No public bind, ACL/firewall/certificate/Funnel
changes or automatic proxy activation. No authorization headers,
credentials, sessions, screen data or token file contents are logged. A private
proxy requires separate operator authorization, access control and TLS. Encoded
responses are capped to 10,000,000 bytes, video raw bytes to 7 MiB, images to
5 MiB; input body/frame 256 KiB and tool args 64 KiB. DELETE/cancel does not undo
already performed effects, and artifacts already delivered cannot be revoked.
