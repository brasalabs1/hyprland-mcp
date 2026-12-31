# Private deployment (Arch Linux / Hyprland)

The binary defaults to stdio. The optional Streamable HTTP server requires an owner-only bearer file and a strict Host check. A service starts only after the owner's real Hyprland session starts. It must not become a public or boot-wide remote-control daemon. Keep the platform plugin private to the owner's personal workspace.

## Transports and isolation

- Local tool clients: stdio or authenticated loopback HTTP on a chosen unused port.
- ChatGPT: official [Secure MCP Tunnel](https://developers.openai.com/api/docs/guides/secure-mcp-tunnels), stdio child. The tunnel opens outbound HTTPS, no inbound port. Use a restricted runtime key with only Tunnels Read + Use, never an admin/model API key. Associate only the authorized personal workspace and organization. Do not publish or share the connector; leave normal tool approval controls in place. Captures and videos delivered to a remote client leave the local machine; they are not automatically uploaded.
- Other explicitly authorized machines: direct HTTP on the assigned Tailscale IPv4, using its encrypted private network, not a public service. The server verifies the IP belongs to tailscale0, binds the socket to that interface and the exact IP, checks Host and requires the separate bearer. Browser Origin is refused in direct mode; configure actual MCP native clients. Do not allow untrusted tailnet peers to obtain the bearer. No Tailscale ACL change, Funnel, global HTTPS/certificate enablement, public DNS publication or IP forwarding is required. This direct transport has WireGuard protection between tailnet nodes but is not application-layer TLS. Bypass all HTTP proxies for the exact assigned tailnet IP and MagicDNS hostname using client-specific no-proxy settings (e.g. NO_PROXY and trust_env=false where supported), do not follow redirects, and use a distinct bearer provisioned only to the authorized peer.
- Each HTTP instance admits one authenticated MCP session at a time; it exits after DELETE or inactivity and is restarted by systemd. Different instances have separate process-scoped observations/recordings. Foreground actions share a cooperative desktop lock; no guarantee of simultaneous independent physical mouse or keyboard.

## Service configuration

Use the provided units in `~/.config/systemd/user/` and executable scripts in `~/.local/bin/`. Keep both binary files there and install the official tunnel-client release from <https://github.com/openai/tunnel-client/releases/latest>, verifying the published checksum.

Create `~/.config/hyprland-mcp` with mode 0700. Generate a separate high-entropy bearer for each HTTP instance using a local secret generator; save to `http.token` and `tailnet.token` with mode 0600. Save the runtime key to `tunnel-runtime.key` with mode 0600. Never include keys in shell arguments, logs, screenshots, source control or shared chat. Keep a rotation date and revoke superseded keys.

Create these owner-only environment files:

```
# http.env
MCP_PORT=18787
# tailnet.env
MCP_TAILNET_PORT=18788
MCP_TAILNET_HOST=your-device.your-tailnet.ts.net
# tunnel.env
MCP_CONTROL_PROXY=http://127.0.0.1:8228
```

Choose actual available ports/hostname and, for the tunnel, the approved outbound proxy for the machine. If no proxy is used, adapt the unit locally to omit the control-plane proxy flag. Local stdio and private HTTP do not use the OpenAI control-plane proxy.

Create the Tunnel profile using the personal tunnel ID and a protected file reference, not the secret value:

```sh
tunnel-client init --sample sample_mcp_stdio_local \
  --profile hyprland-mcp-jarvis --tunnel-id '<tunnel_id>' \
  --control-plane-api-key-ref "file:$HOME/.config/hyprland-mcp/tunnel-runtime.key" \
  --mcp-command "$HOME/.local/bin/hyprland-mcp" \
  --health-listen-addr 127.0.0.1:0
tunnel-client doctor --profile hyprland-mcp-jarvis --explain
```

Test the prepared units with `systemd-analyze --user verify`, run `systemctl --user daemon-reload`, and invoke `hyprland-mcp-session-start` from the active Hyprland session. It imports only the required session identifiers (including XDG_SESSION_ID) and starts the target. Integrate the same script in the compositor's startup callback if the owner explicitly wants persistence. The watcher stops the target when the graphical session disappears; session lock checks remain enforced for each tool. Do not enable user-manager linger just for this project. Full restart/reboot validation can be performed at an agreed maintenance time; a real graphical login is required.

The tunnel health listener is loopback-only and the admin UI stays disabled. Check `/readyz` and `/health/mcp` from the local session and confirm a real read-only `desktop_status` through the private ChatGPT plugin. If the plugin is connected but the current agent's tool catalog has not refreshed, start a new authorized conversation to test availability. Confirm the tailnet endpoint from a separate authorized peer, first without a bearer (401), then using a securely provisioned authorized bearer if appropriate. Do not copy the bearer into command transcripts.

## Rollback

Stop only this target with `systemctl --user stop hyprland-mcp-session.target`. Remove its explicit Hyprland startup hook (preserve the remainder of the user's compositor configuration). Disconnect the private plugin and delete only the tunnel created for this service if the owner requests removal. Revoke its runtime credential and rotate/revoke the HTTP bearers. Do not delete or reconfigure other tunnels, user services, ACLs, repositories or app permissions.
