# Record a test clip and review it

One tool: recording. Window-only silent MP4; 1–150s, fps 1–5 (default 2), max edge 960, MP4 ≤7 MiB. Choose shortest useful clip (e.g. 3s); no scope expansion.

- Start: {"action":"start","window_id":"<observed-id>","duration_seconds":3,"fps":2,"confirm":true}
- Status: {"action":"status","recording_id":"<clip-id>"}
- Stop: {"action":"stop","recording_id":"<clip-id>"} (reserved capacity; monitor status).
- Frame: {"action":"frame","recording_id":"<clip-id>","timestamp_seconds":0.5}
- Delete: {"action":"delete","recording_id":"<clip-id>"}

Start APPLIED_UNVERIFIED is acceptance, not saved video. Status recording/stopping/completed/failed; only completed exposes exact resource_uri (hyprland://recording/<clip-id>). Check actual frames/duration: best-effort capture may be shorter than wall time. Frame timestamp must be 0 ≤ t < actual duration; sampled timestamp floors to frame interval. If client supports MP4 blob, resources/read exact URI; otherwise selected JPEG frames, not raw base64 prompt. No automatic upload, desktop-wide or microphone/system-audio recording.

Session-memory clip expires after 600s; stop before delete (completed/failed only). Expiry/deletion invalidates subsequent reads; already delivered bytes cannot be revoked. Never restart on uncertainty or silently switch target. Target loss/lock or capture failure may stop clip. No automatic replay.
