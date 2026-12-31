//! Bounded, explicit window recording. Artifacts are session-local memory only.
use crate::{ToolError, ToolOutput, desktop};
use serde_json::{Value, json};
use std::{
    process::Stdio,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
    time::{Instant, sleep, timeout},
};

const VIDEO_CAP: usize = 7 * 1024 * 1024;
const FRAME_CAP: usize = 2 * 1024 * 1024;
const TTL: Duration = Duration::from_secs(600);
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(3);
const FINALIZE_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_EDGE: u64 = 960;

fn err(code: &str, msg: &str) -> ToolError {
    ToolError::new(code, msg)
}

struct Clip {
    id: String,
    window_id: String,
    fps: u64,
    seconds: u64,
    started: Instant,
    stop: Arc<AtomicBool>,
    state: ClipState,
}

enum ClipState {
    Recording,
    Complete {
        video: Arc<Vec<u8>>,
        frames: u64,
        elapsed_ms: u64,
        finished: Instant,
    },
    Failed {
        error: ToolError,
        finished: Instant,
    },
}

static CLIP: LazyLock<Mutex<Option<Clip>>> = LazyLock::new(|| Mutex::new(None));

fn registry() -> Result<std::sync::MutexGuard<'static, Option<Clip>>, ToolError> {
    let mut g = CLIP
        .lock()
        .map_err(|_| err("backend_failed", "Recording registry unavailable"))?;
    if g.as_ref().is_some_and(|c| match &c.state {
        ClipState::Complete { finished, .. } | ClipState::Failed { finished, .. } => {
            finished.elapsed() >= TTL
        }
        ClipState::Recording => false,
    }) {
        *g = None;
    }
    Ok(g)
}

fn valid_id(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok_and(|u| u.to_string() == id)
}

fn id_arg(args: &Value) -> Result<&str, ToolError> {
    args["recording_id"]
        .as_str()
        .filter(|id| valid_id(id))
        .ok_or_else(|| {
            err(
                "invalid_argument",
                "Recording ID must be returned by record_start",
            )
        })
}

fn lookup<'a>(g: &'a Option<Clip>, id: &str) -> Result<&'a Clip, ToolError> {
    g.as_ref()
        .filter(|c| c.id == id)
        .ok_or_else(|| err("not_found", "No recording with this ID in this session"))
}

fn status(c: &Clip) -> Value {
    let mut out = json!({
        "state":"NO_EFFECT", "recording_id":c.id, "window_id":c.window_id,
        "fps":c.fps, "requested_duration_seconds":c.seconds,
        "audio":false, "ttl_seconds":TTL.as_secs(), "storage":"session_memory",
        "sampling":"best_effort_frames; playback duration may be shorter than wall-clock time",
        "freshness":"toplevel buffer freshness is not guaranteed; selected window must remain visible",
        "privacy":"known sensitive classes/focus are rejected where observable; no automatic pixel redaction; select non-sensitive test content only",
        "start_receipt":"registration only; first video frame and encoder output are not yet verified",
        "stop_method":"use recording action stop with recording_id; cancelling a completed start request is not a stop"

    });
    match &c.state {
        ClipState::Recording => {
            out["recording_status"] = json!(if c.stop.load(Ordering::Acquire) {
                "stopping"
            } else {
                "recording"
            });
            out["elapsed_ms"] = json!(c.started.elapsed().as_millis());
        }
        ClipState::Complete {
            video,
            frames,
            elapsed_ms,
            ..
        } => {
            out["recording_status"] = json!("completed");
            out["bytes"] = json!(video.len());
            out["frames"] = json!(frames);
            out["elapsed_ms"] = json!(elapsed_ms);
            out["duration_seconds"] = json!(*frames as f64 / c.fps as f64);
            out["resource_uri"] = json!(format!("hyprland://recording/{}", c.id));
            out["mime_type"] = json!("video/mp4");
        }
        ClipState::Failed { error, .. } => {
            out["recording_status"] = json!("failed");
            out["error"] = json!({"code":error.code, "message":error.message});
        }
    }
    out
}

async fn visible_window(id: &str) -> Result<Value, ToolError> {
    desktop::require_unlocked().await?;
    let w = desktop::resolve_window(id).await?;
    if w["visible"] != true || w["hidden"] != false {
        return Err(err(
            "stale",
            "Recording target must remain visible and mapped; hidden capture is not supported",
        ));
    }
    crate::accessibility::require_nonsensitive_class(&w)?;
    // AT-SPI does not expose all custom/inactive controls. Only a known sensitive
    // observation or changed/locked target is a definitive deny; missing/incomplete
    // discovery is not a claim of safety. Selected content must be non-sensitive.
    if let Ok(result) = timeout(
        Duration::from_millis(500),
        crate::accessibility::require_nonsensitive_focus(id),
    )
    .await
        && let Err(error) = result
        && !focus_unknown(&error)
    {
        return Err(error);
    }
    desktop::require_unlocked().await?;
    let after = desktop::resolve_window(id).await?;
    crate::accessibility::require_nonsensitive_class(&after)?;
    if after["visible"] != true
        || after["hidden"] != false
        || after["stableId"] != w["stableId"]
        || after["size"] != w["size"]
    {
        return Err(err("stale", "Recording target changed during focus guard"));
    }
    Ok(after)
}

fn focus_unknown(error: &ToolError) -> bool {
    matches!(
        error.code.as_str(),
        "unsupported" | "backend_failed" | "deadline_exceeded" | "not_found"
    )
}

fn spawn_encoder(fps: u64) -> Result<Child, ToolError> {
    Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-f",
            "image2pipe",
            "-framerate",
            &fps.to_string(),
            "-c:v",
            "mjpeg",
            "-i",
            "pipe:0",
            "-an",
            "-vf",
            "pad=ceil(iw/2)*2:ceil(ih/2)*2",
            "-c:v",
            "libx264",
            "-threads",
            "1",
            "-preset",
            "ultrafast",
            "-pix_fmt",
            "yuv420p",
            "-crf",
            "29",
            "-maxrate",
            "320k",
            "-bufsize",
            "640k",
            "-movflags",
            "frag_keyframe+empty_moov+default_base_moof",
            "-f",
            "mp4",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| err("unsupported", "ffmpeg video encoder unavailable"))
}

async fn bounded_bytes<R: tokio::io::AsyncRead + Unpin>(
    reader: R,
    cap: usize,
) -> Result<Vec<u8>, ToolError> {
    let mut bytes = Vec::new();
    reader
        .take(cap as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| err("backend_failed", "Recording pipeline read failed"))?;
    if bytes.len() > cap {
        return Err(err(
            "resource_exhausted",
            "Recording output exceeds byte limit",
        ));
    }
    Ok(bytes)
}

async fn capture(id: &str) -> Result<(Vec<u8>, (u64, u64)), ToolError> {
    let w = visible_window(id).await?;
    let o = desktop::capture_window_for_recording(json!({
        "window_id":id, "format":"jpeg", "quality":65, "max_edge":MAX_EDGE,
    }))
    .await?;
    let post = visible_window(id).await?;
    if post["size"] != w["size"] || post["stableId"] != w["stableId"] {
        return Err(err(
            "stale",
            "Recording target identity or geometry changed during frame",
        ));
    }
    let dims = (
        o.data["width"]
            .as_u64()
            .ok_or_else(|| err("backend_failed", "Capture width absent"))?,
        o.data["height"]
            .as_u64()
            .ok_or_else(|| err("backend_failed", "Capture height absent"))?,
    );
    let (bytes, mime) = o
        .image
        .ok_or_else(|| err("backend_failed", "Capture frame absent"))?;
    if mime != "image/jpeg"
        || bytes.len() > FRAME_CAP
        || dims.0 == 0
        || dims.1 == 0
        || dims.0 > MAX_EDGE + 1
        || dims.1 > MAX_EDGE + 1
    {
        return Err(err(
            "resource_exhausted",
            "Capture exceeds recording bounds",
        ));
    }
    Ok((bytes, dims))
}

async fn encode(
    id: &str,
    fps: u64,
    seconds: u64,
    stop: Arc<AtomicBool>,
    cancelled: Option<Arc<AtomicBool>>,
) -> Result<(Vec<u8>, u64, u64), ToolError> {
    if cancelled
        .as_ref()
        .is_some_and(|f| f.load(Ordering::Acquire))
    {
        return Err(err("cancelled", "Start request cancelled"));
    }
    let mut child = spawn_encoder(fps)?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| err("backend_failed", "Encoder input unavailable"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| err("backend_failed", "Encoder output unavailable"))?;
    let started = Instant::now();
    let end = started + Duration::from_secs(seconds);
    let interval = Duration::from_secs_f64(1. / fps as f64);
    let is_cancelled = || {
        cancelled
            .as_ref()
            .is_some_and(|f| f.load(Ordering::Acquire))
    };
    let feed = async {
        let mut stdin = stdin;
        let mut frames = 0_u64;
        let mut dims = None;
        let mut next = started;
        while frames < fps * seconds && !stop.load(Ordering::Acquire) && Instant::now() < end {
            if next > Instant::now() {
                sleep(next.saturating_duration_since(Instant::now())).await;
            }
            if is_cancelled() {
                return Err(err("cancelled", "Start request cancelled; clip discarded"));
            }
            if stop.load(Ordering::Acquire) || Instant::now() >= end {
                break;
            }
            let (bytes, shape) = timeout(CAPTURE_TIMEOUT, capture(id))
                .await
                .map_err(|_| err("deadline_exceeded", "Recording frame capture timed out"))??;
            if dims.is_some_and(|x| x != shape) {
                return Err(err("stale", "Recording target was resized; clip discarded"));
            }
            dims = Some(shape);
            if is_cancelled() {
                return Err(err("cancelled", "Start request cancelled; clip discarded"));
            }
            if stop.load(Ordering::Acquire) || Instant::now() >= end {
                break;
            }
            timeout(Duration::from_secs(1), stdin.write_all(&bytes))
                .await
                .map_err(|_| err("deadline_exceeded", "Encoder input stalled"))?
                .map_err(|_| err("backend_failed", "Encoder input failed"))?;
            frames += 1;
            next += interval;
            if next < Instant::now() {
                next = Instant::now();
            }
        }
        drop(stdin);
        if frames == 0 {
            return Err(err("cancelled", "No frames captured; clip discarded"));
        }
        Ok((frames, started.elapsed().as_millis() as u64))
    };
    let finish = async {
        let ((frames, elapsed), video) = tokio::try_join!(feed, bounded_bytes(stdout, VIDEO_CAP))?;
        let status = child
            .wait()
            .await
            .map_err(|_| err("backend_failed", "Encoder wait failed"))?;
        if is_cancelled() {
            return Err(err("cancelled", "Start request cancelled; clip discarded"));
        }
        if !status.success() || video.get(4..8) != Some(b"ftyp") {
            return Err(err(
                "backend_failed",
                "Encoder did not produce a valid MP4 header",
            ));
        }
        Ok((video, frames, elapsed))
    };
    timeout(Duration::from_secs(seconds) + FINALIZE_TIMEOUT, finish)
        .await
        .map_err(|_| err("deadline_exceeded", "Recording encoder deadline exceeded"))?
}

async fn run(
    id: String,
    window_id: String,
    seconds: u64,
    fps: u64,
    stop: Arc<AtomicBool>,
    cancelled: Option<Arc<AtomicBool>>,
) {
    let result = encode(&window_id, fps, seconds, stop, cancelled.clone()).await;
    if cancelled
        .as_ref()
        .is_some_and(|f| f.load(Ordering::Acquire))
    {
        if let Ok(mut g) = registry()
            && g.as_ref().is_some_and(|c| c.id == id)
        {
            *g = None;
        }
        return;
    }
    if let Ok(mut g) = registry()
        && let Some(c) = g.as_mut().filter(|c| c.id == id)
    {
        c.state = match result {
            Ok((video, frames, elapsed_ms)) => ClipState::Complete {
                video: Arc::new(video),
                frames,
                elapsed_ms,
                finished: Instant::now(),
            },
            Err(error) => ClipState::Failed {
                error,
                finished: Instant::now(),
            },
        };
    }
    sleep(TTL).await;
    if let Ok(mut g) = registry()
        && g.as_ref().is_some_and(|c| c.id == id)
    {
        *g = None;
    }
}

fn validate_start(args: &Value) -> Result<(&str, u64, u64), ToolError> {
    if args["confirm"] != true {
        return Err(err(
            "permission_denied",
            "Explicit confirmation of selected window recording required",
        ));
    }
    if !args["region"].is_null() {
        return Err(err(
            "unsupported",
            "Relative-region recording is not implemented; select the entire window",
        ));
    }
    let id = args["window_id"]
        .as_str()
        .ok_or_else(|| err("invalid_argument", "window_id required"))?;
    let seconds = args["duration_seconds"]
        .as_u64()
        .filter(|x| (1..=150).contains(x))
        .ok_or_else(|| {
            err(
                "invalid_argument",
                "duration_seconds must be an integer from 1 to 150",
            )
        })?;
    let fps = if args["fps"].is_null() {
        Some(2)
    } else {
        args["fps"].as_u64()
    }
    .filter(|x| (1..=5).contains(x))
    .ok_or_else(|| err("invalid_argument", "fps must be an integer from 1 to 5"))?;
    Ok((id, seconds, fps))
}

fn completed(id: &str) -> Result<(Arc<Vec<u8>>, f64, u64), ToolError> {
    if !valid_id(id) {
        return Err(err("invalid_argument", "Invalid recording ID"));
    }
    let g = registry()?;
    let c = lookup(&g, id)?;
    match &c.state {
        ClipState::Complete { video, frames, .. } => {
            Ok((video.clone(), *frames as f64 / c.fps as f64, c.fps))
        }
        _ => Err(err("not_ready", "Only completed clips can be read")),
    }
}

fn same_live_video(c: &Option<Clip>, id: &str, video: &Arc<Vec<u8>>) -> bool {
    c.as_ref().is_some_and(|c| {
        c.id == id
            && match &c.state {
                ClipState::Complete {
                    video: current,
                    finished,
                    ..
                } => finished.elapsed() < TTL && Arc::ptr_eq(current, video),
                _ => false,
            }
    })
}

fn recheck_live_video(id: &str, video: &Arc<Vec<u8>>) -> Result<(), ToolError> {
    let g = registry()?;
    if !same_live_video(&g, id, video) {
        return Err(err("not_found", "Clip deleted or expired during read"));
    }
    Ok(())
}

pub fn shutdown() {
    if let Ok(mut g) = registry() {
        if let Some(c) = g.as_ref() {
            c.stop.store(true, Ordering::Release);
        }
        *g = None;
    }
}

pub async fn read_video(id: &str) -> Result<Vec<u8>, ToolError> {
    desktop::require_unlocked().await?;
    let (video, _, _) = completed(id)?;
    let bytes = (*video).clone();
    desktop::require_unlocked().await?;
    recheck_live_video(id, &video)?;
    Ok(bytes)
}

pub async fn completed_recordings() -> Vec<(String, usize)> {
    if desktop::require_unlocked().await.is_err() {
        return Vec::new();
    }
    registry()
        .ok()
        .and_then(|g| {
            g.as_ref().and_then(|c| match &c.state {
                ClipState::Complete { video, .. } => Some(vec![(c.id.clone(), video.len())]),
                _ => None,
            })
        })
        .unwrap_or_default()
}

async fn extract_frame(video: Arc<Vec<u8>>, timestamp: f64) -> Result<Vec<u8>, ToolError> {
    let mut child = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-i",
            "pipe:0",
            "-ss",
            &format!("{timestamp:.6}"),
            "-frames:v",
            "1",
            "-an",
            "-c:v",
            "mjpeg",
            "-threads",
            "1",
            "-f",
            "image2pipe",
            "pipe:1",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| err("unsupported", "ffmpeg decoder unavailable"))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| err("backend_failed", "Decoder input unavailable"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| err("backend_failed", "Decoder output unavailable"))?;
    let feed = async {
        // Decoder stops after one frame and can close the input pipe early.
        let result = stdin.write_all(&video).await;
        drop(stdin);
        if result
            .as_ref()
            .is_err_and(|e| e.kind() != std::io::ErrorKind::BrokenPipe)
        {
            return Err(err("backend_failed", "Decoder input failed"));
        }
        Ok(())
    };
    timeout(FINALIZE_TIMEOUT, async {
        let (_, image) = tokio::try_join!(feed, bounded_bytes(stdout, FRAME_CAP))?;
        let status = child
            .wait()
            .await
            .map_err(|_| err("backend_failed", "Decoder wait failed"))?;
        if !status.success() || image.get(..2) != Some(&[0xff, 0xd8]) {
            return Err(err("not_found", "No decoded image at requested timestamp"));
        }
        Ok(image)
    })
    .await
    .map_err(|_| err("deadline_exceeded", "Frame decoder timed out"))?
}

pub async fn call(name: &str, args: Value) -> Result<ToolOutput, ToolError> {
    match name {
        "record_start" => {
            let (id, seconds, fps) = validate_start(&args)?;
            visible_window(id).await?;
            if crate::domain::cancellation_requested() {
                return Err(err("cancelled", "Recording start cancelled"));
            }
            let mut g = registry()?;
            if g.is_some() {
                return Err(err(
                    "busy",
                    "One clip per session; stop/delete the previous clip or wait for expiration",
                ));
            }
            let recording_id = uuid::Uuid::new_v4().to_string();
            let stop = Arc::new(AtomicBool::new(false));
            let clip = Clip {
                id: recording_id.clone(),
                window_id: id.to_owned(),
                fps,
                seconds,
                started: Instant::now(),
                stop: stop.clone(),
                state: ClipState::Recording,
            };
            let mut response = status(&clip);
            response["state"] = json!("APPLIED_UNVERIFIED");
            *g = Some(clip);
            tokio::spawn(run(
                recording_id,
                id.to_owned(),
                seconds,
                fps,
                stop,
                crate::domain::cancellation_token(),
            ));
            Ok(ToolOutput::json(response))
        }
        "record_status" => {
            let g = registry()?;
            Ok(ToolOutput::json(status(lookup(&g, id_arg(&args)?)?)))
        }
        "record_stop" => {
            let id = id_arg(&args)?;
            let changed = {
                let g = registry()?;
                let c = lookup(&g, id)?;
                if crate::domain::cancellation_requested() {
                    return Err(err("cancelled", "Stop cancelled before effect"));
                }
                matches!(&c.state, ClipState::Recording) && !c.stop.swap(true, Ordering::AcqRel)
            };
            let deadline = Instant::now() + FINALIZE_TIMEOUT;
            loop {
                let mut response = {
                    let g = registry()?;
                    let c = lookup(&g, id)?;
                    status(c)
                };
                if changed {
                    response["state"] = json!("APPLIED_VERIFIED");
                }
                if response["recording_status"] != "stopping" || Instant::now() >= deadline {
                    return Ok(ToolOutput::json(response));
                }
                sleep(Duration::from_millis(100)).await;
            }
        }
        "record_frame" => {
            let id = id_arg(&args)?;
            desktop::require_unlocked().await?;
            let (video, duration, fps) = completed(id)?;
            let ts = args["timestamp_seconds"]
                .as_f64()
                .filter(|t| t.is_finite() && *t >= 0. && *t < duration)
                .ok_or_else(|| {
                    err(
                        "invalid_argument",
                        "Timestamp must be within completed clip duration",
                    )
                })?;
            let sampled_timestamp = (ts * fps as f64).floor() / fps as f64;
            let bytes = extract_frame(video.clone(), sampled_timestamp).await?;
            desktop::require_unlocked().await?;
            recheck_live_video(id, &video)?;
            Ok(ToolOutput::image(
                json!({"state":"NO_EFFECT","recording_id":id,"timestamp_seconds":ts,"sampled_timestamp_seconds":sampled_timestamp}),
                bytes,
                "image/jpeg",
            ))
        }
        "record_delete" => {
            let id = id_arg(&args)?;
            let mut g = registry()?;
            let c = lookup(&g, id)?;
            if matches!(c.state, ClipState::Recording) {
                return Err(err(
                    "busy",
                    "Stop recording first; delete after encoder finishes",
                ));
            }
            *g = None;
            Ok(ToolOutput::json(
                json!({"state":"APPLIED_VERIFIED","recording_id":id,"recording_status":"deleted"}),
            ))
        }
        _ => Err(err("unsupported", "Unknown recording tool")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_recording_arguments() {
        assert!(
            validate_start(
                &json!({"window_id":"win-example","confirm":true,"duration_seconds":150,"fps":5})
            )
            .is_ok()
        );
        for bad in [
            json!({"window_id":"id","confirm":false,"duration_seconds":1,"fps":1}),
            json!({"window_id":"id","confirm":true,"duration_seconds":151,"fps":1}),
            json!({"window_id":"id","confirm":true,"duration_seconds":1,"fps":0}),
            json!({"window_id":"id","confirm":true,"duration_seconds":1,"fps":1,"region":{"x":1}}),
        ] {
            assert!(validate_start(&bad).is_err());
        }
    }
    #[test]
    fn sensitive_or_stale_focus_never_falls_back_to_unobserved() {
        assert!(!focus_unknown(&err("permission_denied", "known sensitive")));
        assert!(!focus_unknown(&err("stale", "identity changed")));
        assert!(focus_unknown(&err("unsupported", "unknown")));
        assert!(
            crate::accessibility::require_nonsensitive_class(
                &json!({"class":"org.keepassxc.KeePassXC"})
            )
            .is_err()
        );
        assert!(
            crate::accessibility::require_nonsensitive_class(&json!({"class":"kitty"})).is_err()
        );
    }

    #[test]
    fn live_video_requires_same_id_and_generation_and_unexpired_arc() {
        let bytes = Arc::new(vec![1]);
        let id = uuid::Uuid::new_v4().to_string();
        let mut c = Some(Clip {
            id: id.clone(),
            window_id: "test".into(),
            fps: 1,
            seconds: 1,
            started: Instant::now(),
            stop: Arc::new(AtomicBool::new(false)),
            state: ClipState::Complete {
                video: bytes.clone(),
                frames: 1,
                elapsed_ms: 1000,
                finished: Instant::now(),
            },
        });
        assert!(same_live_video(&c, &id, &bytes));
        assert!(!same_live_video(&c, "other", &bytes));
        assert!(!same_live_video(&c, &id, &Arc::new(vec![1])));
        if let Some(Clip {
            state: ClipState::Complete { finished, .. },
            ..
        }) = c.as_mut()
        {
            *finished = Instant::now() - TTL;
        }
        assert!(!same_live_video(&c, &id, &bytes));
        assert!(!same_live_video(&None, &id, &bytes));
    }

    #[test]
    fn canonical_ids_only() {
        assert!(valid_id("01234567-89ab-cdef-0123-456789abcdef"));
        assert!(!valid_id("rec-../secret"));
        assert!(!valid_id("01234567-89AB-CDEF-0123-456789abcdef"));
    }
    #[tokio::test]
    async fn bounded_reader_rejects_overflow() {
        assert_eq!(bounded_bytes(&b"123"[..], 3).await.unwrap(), b"123");
        assert_eq!(
            bounded_bytes(&b"1234"[..], 3).await.unwrap_err().code,
            "resource_exhausted"
        );
    }
}
