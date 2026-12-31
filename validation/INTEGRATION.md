# Integration checkpoint — 31 December 2026

Single draft PR #1. All 30 tool schemas and eleven static guide resources are exposed over real rmcp stdio. Recording adds a scoped dynamic MP4 resource per completed clip. Unknown/local-file/traversal URIs, oversized 300 KiB request and invalid tool arguments are rejected, with transport recovery.

Two independent review cycles plus focused recording review identified and drove changes to preflight receipt effect classification, typed request-ID collisions, stale window/accessibility identities, semantic ambiguity, GTK4 sensitive/visible state, pointer synchronization and timestamps, held-input release, layer-shell checks, capture and catalog bounds, cooperative cancellation, stop prioritization and temporary media revocation. No claim is made that physical input is atomic with concurrent human use.

## Prior runtime evidence

- Independent real GTK suite: 56 PASS, 0 FAIL, 1 UNSUPPORTED (directed raw background key with unknown internal focus), 3 NOT_TESTED. Semantic background text/button/tab, native click/right click/drag and vertical wheel events, active/inactive window captures, move/resize/close and focused targeted key verified.
- Supplemental synthetic fullscreen JPEG at 1920×1080, region PNG at 200×120, and real switching to an empty workspace and restoring original verified. Horizontal scroll protocol reached GTK but no application event/adjustment could be proven; this is now explicitly unsupported and rejected before any pointer motion or event. No horizontal success claim.
- First real recording produced a 19,003-byte H.264 MP4, four video packets, duration 2.000s, 876×960, no audio; two separated timestamp frames differed, deletion revoked the resource. Subsequent review changes required a fresh test.
- No real-app input, persistent screenshots or recordings, remote endpoint, privilege elevation or system settings changes. Only synthetic windows used for graphical tests.

## Current limitations

Foreground mouse/keyboard share the user's session. Popups and concurrent physical input can change routing; target checks cannot guarantee all compositor decisions are atomic. Raw background keys require observable nonsensitive internal focus; use AT-SPI semantic operations where supported. Horizontal scroll is unsupported. Capture fallback and pointer coordinate handling are validated for a single unit-scale unrotated monitor, not every multi-monitor/scale/rotation configuration. Capture of an entire inactive workspace is not implemented. Recording is explicit window-only, silent, memory-only, bounded to 150 seconds and 8 MiB; microphone narration is a future option, not implemented. The first capture tests do not demonstrate an entire 150-second clip. In-flight cancellation is cooperative, already delivered effects cannot be retracted. Media deletion revokes later reads but not bytes already returned to a client.

The hosted GitHub Actions runs 52967475202 and 52967474512 failed to start because of account payments/spending limits (job 163995016133, runner_id=0, zero steps). This is neither a passing remote CI nor code failure; no billing settings altered.

## Final candidate

### HTTP and authenticated private transport

- Binary SHA256 972fa0ab9324e13343e1e982e9c389f53184b4413b1f2bc7c63fbec193cd2db9: Rust 46/46, Python 7/7, stdio contract 34/34, HTTP contract 43/43, build/Clippy/rustfmt clean. Regression for immediate rebind following active close passed; a simultaneous listener was rejected.
- Actual owner-authorized Tailnet: listener restricted to the exact assigned IPv4 on tailscale0 via SO_BINDTODEVICE; no wildcard bind, Serve, Funnel, global HTTPS enablement or ACL change. Independent peer received HTTP 401 without a bearer. From the host's Tailnet-bound client, two consecutive authenticated MCP sessions each initialized, observed an unlocked desktop via desktop_status, and closed. The systemd service recovered and remained active. Local loopback also returned 401 without a token and accepted the authorized session. No persistent bearer was transmitted to another peer during test.
- Official Secure MCP Tunnel v0.0.23 installed from verified release checksum. Private personal org/workspace association, restricted runtime key, control-plane HTTPS through configured local proxy. Doctor passed; healthz, readyz and health/mcp HTTP 200. The ChatGPT plugin was created and connected with default low-risk permission behavior intact. Real ChatGPT desktop_status first exposed missing XDG_SESSION_ID in service environment; corrected startup import rather than bypassing session guard, retest unlocked/capture/window operations true. Jarvis directly called the connector and verified workspace 5→7→5 and subsequent 1/2/3/7, capture and click. Read-only live inventory calls confirmed six tool results, timing 11–669 ms backend (tunnel/frontend overhead separate).
- systemd user session target plus monitor, local HTTP, direct Tailnet HTTP and OpenAI tunnel active; real on-login hook installed and Lua syntax checked. Service stop/start and HTTP restart verified; full reboot not performed.

### Graphics and recording

The previous binary SHA256 3cad52148566fd026196efa01af0f7a2c4cbc2187644d911f690e894644ece5d (same graphical backends, later transport-only fixes) passed real synthetic GTK E2E 70 PASS / 0 FAIL / 1 explicit unsupported / 3 grouped not tested; supplemental 5/5 (screen + region, workspace switch, horizontal rejection without effect, cooperative and nonexistent cancellation); MP4 lifecycle 1/1 (14,379 bytes, three video packets, 1.500s, 876×960, no audio, timestamp frames differ, revoked after delete). Do not sum overlapping suites as distinct requirements.

Real Brave usage exposed missing AT-SPI app registration: foreground typing was rejected before effect. Do not relax the sensitive-focus guard; investigate with a separate synthetic profile and distinguish missing accessibility from ambiguous identity.

### Final candidate, browser and guide compatibility

Binary SHA256 2f27201aeb0eb7ba16869e01921392ff5d12559c5adbc6257bdf624d2a562b72 (rebuilt after adding MIT package metadata): Rust 47/47, Python 8/8, MCP stdio 39/39, HTTP 44/44, strict Clippy and format/build PASS. All 11 native guides and compact desktop_status(guide=...) responses matched the canonical Markdown; invalid names, paths and dynamic media URIs were safely denied. Real graphical E2E 75 PASS / 0 FAIL / 1 explicit UNSUPPORTED / 3 grouped NOT_TESTED; supplemental 5/5 and recorded MP4 lifecycle 1/1, 14,379 bytes, three packets, 1.500s, 876×960, no audio, timestamp frames differ, resource revocation confirmed. These suites overlap, so counts must not be added as independent features.

The independent browser test used a disposable Brave profile in the normal graphical session with complete renderer accessibility, GTK_MODULES=atk-bridge, NO_AT_BRIDGE=0 and ACCESSIBILITY_ENABLED=1 (combined parameters; individual causality not established). Exactly one application and matching window/PID were identified via AT-SPI, a synthetic public field received AXTEST and DOM transition was observed; a protected field was rejected permission_denied/NO_EFFECT. The disposable browser was closed and prior focus restored. Existing user browser with accessibility absent remains unchanged; guarded typing is unsupported there until the owner chooses to relaunch with appropriate accessibility settings.

Shared durable evidence is tracked separately in issue #2 and is not part of this PR.
