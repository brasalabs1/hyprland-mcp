# Precise pointer and keyboard input
- Identify exact active visible target with active_window/list_windows; use fresh capture_window that explicitly says pointer-eligible or a scoped foreground snapshot.
- Convert chosen image point using returned origin/scale mapping. Check window and observation IDs before move_pointer, click, scroll or drag. A shared cursor is not a separate pointer; never inject when the user is operating conflicting UI.
- Before text input use accessibility_tree to locate an unambiguous non-sensitive editable field where possible; type_text uses explicit window and delivery. No implicit Return.
- press_key only when specifically useful and the requested action is authorized. Submission/close/destructive shortcut requires confirmation when applicable. Do not enter credentials or use unknown field.
- For drag, send bounded points and duration; verify release and intended postcondition. If geometry/focus changes or another surface overlaps, stop and re-observe. UNKNOWN never means retry.
