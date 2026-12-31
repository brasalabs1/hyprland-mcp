# Choose the cheapest useful observation
- If you only need location or identity, list_windows/list_workspaces/list_monitors is cheaper than images.
- For a control by name, accessibility_tree is preferred; use capture_window when semantic information is missing or visual confirmation is necessary.
- capture_window identifies the target explicitly; it can return the image of an inactive window. Hidden clients may return stale/unchanged buffers. Do not infer pixel-accurate whole inactive workspace from one window.
- capture_screen only if the user requested or authorized screen scope; select output when possible. capture_region uses a valid observation and logical rectangle. Avoid unrelated pixels.
- For any click, use metadata mapping screenshot pixels to logical coordinates, and only a pointer-eligible fresh observation. Never reuse a crop after move/resize/focus change. 
- Return images through MCP image content (JPEG for ordinary reading, PNG for precision). A text-only model can use the accessibility tree instead. Never save or forward captures unless explicitly requested.
