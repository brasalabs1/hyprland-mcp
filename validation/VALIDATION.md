# Native desktop validation — Arch/Linux Hyprland 0.56.2
Run: 31 December 2026, actual notebook Wayland session; synthetic GTK4 fixture only.
No sudo, installation, external network, changes to accessibility settings, or real-app input.

| Test | Observable result | Verdict |
|---|---|---|
| AT-SPI discovery | org.a11y.Bus available; GTK4 synthetic frame exact name; exposed roles text, button, page tab list, and page tab children | PASS |
| Semantic text input | EditableText.set_text_contents returned true; fixture recorded exact synthetic text | PASS |
| Semantic button | Action.get_n_actions exposed click; do_action(0) returned true; fixture independently recorded button event (asynchronous, observed at later check) | PASS |
| Semantic tab selection | Selection.select_child(1) returned true; fixture recorded switch-page index 1 | PASS |
| Background keyboard | Lua hl.dsp.send_key_state(window="address:<verified fixture address>",mods="",key="a",state="down"/"up") each returned ok; fixture recorded resulting text prefixed "a"; active real window unchanged before/after | PASS for tested ASCII key on inactive window |
| Native toplevel capture | grim -T <uniquely resolved fixture identifier> returned 952×1043 JPEG, 38,288 bytes; active window and workspace unchanged | PASS for inactive window, same workspace |
| Cross-workspace | Workspace change not executed during this run because user changed focus; prior independent validation of window capture across workspaces remains valid; no fresh cross-workspace key proof | NOT TESTED |
| Cursor unchanged | User was actively moving cursor while test ran, so no unchanged-coordinate claim; AT-SPI and keyboard commands did not request cursor movement | NOT VERIFIED |

The event log showed, in order: ready; text "validation synthetic string"; tab 1; button; text "avalidation synthetic string". GUI acceptance is not immediate effect, especially semantic button.
No screenshots persisted. Stable AT-SPI element/target identity and asynchronous effect checks are implementation requirements.
