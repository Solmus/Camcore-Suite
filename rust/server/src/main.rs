use std::collections::HashMap;
use std::net::SocketAddr;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command as TokioCommand;
use tokio::sync::{mpsc, Mutex};

const APP_NAME: &str = "Camcore Server";
const APP_VERSION: &str = "1.14";
const PROTOCOL_VERSION: u32 = 2;
const DEFAULT_WS_PORT: u16 = 8765;
const DEFAULT_DISCOVERY_PORT: u16 = 8766;

const MEDIA_VIDEO: u8 = 1;
const MEDIA_AUDIO: u8 = 2;
const MEDIA_H264: u8 = 3;

#[derive(Debug, Clone)]
struct Config {
    resolution: String,
    fps: u32,
    video_enabled: bool,
    audio_enabled: bool,
    auto_rotate: bool,
    flip_h: bool,
    flip_v: bool,
    fit_contain: bool,
    facing: String,
    rotation: i32,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            resolution: "720p".into(),
            fps: 30,
            video_enabled: true,
            audio_enabled: true,
            auto_rotate: true,
            flip_h: false,
            flip_v: false,
            fit_contain: true,
            facing: "environment".into(),
            rotation: 0,
        }
    }
}

struct Status {
    video_ready: bool,
    audio_ready: bool,
    width: u32,
    height: u32,
    rotation: i32,
    stream_resolution: String,
    stream_fps: u32,
    error: String,
    producer_connected: bool,
}

#[derive(Clone)]
enum Out {
    Text(String),
    Binary(Vec<u8>),
}

struct Shared {
    hub: Mutex<HashMap<u64, mpsc::UnboundedSender<Out>>>,
    next_client: AtomicU64,
    config: Mutex<Config>,
    status: Mutex<Status>,
    device_name: String,
    device_id: String,
    ws_port: u16,
    capture_video: Mutex<Option<tokio::task::JoinHandle<()>>>,
    capture_audio: Mutex<Option<tokio::task::JoinHandle<()>>>,
    capture_gen: AtomicU64,
    external_producer: AtomicBool,
}

impl Shared {
    async fn consumer_count(&self) -> usize {
        self.hub.lock().await.len()
    }

    async fn broadcast(&self, out: Out) {
        let mut hub = self.hub.lock().await;
        let mut dead = Vec::new();
        for (id, tx) in hub.iter() {
            if tx.send(out.clone()).is_err() {
                dead.push(*id);
            }
        }
        for id in dead {
            hub.remove(&id);
        }
    }

    async fn send_to(&self, id: u64, out: Out) {
        let hub = self.hub.lock().await;
        if let Some(tx) = hub.get(&id) {
            let _ = tx.send(out);
        }
    }

    async fn status_json(&self) -> Value {
        let (cfg, st, consumers) = {
            let cfg = self.config.lock().await.clone();
            let st = self.status.lock().await;
            let consumers = self.hub.lock().await.len();
            (
                cfg,
                (
                    st.video_ready,
                    st.audio_ready,
                    st.width,
                    st.height,
                    st.rotation,
                    st.stream_resolution.clone(),
                    st.stream_fps,
                    st.error.clone(),
                    st.producer_connected,
                ),
                consumers,
            )
        };
        let (video_ready, audio_ready, width, height, rotation, stream_res, stream_fps, error, producer) =
            st;
        json!({
            "type": "status",
            "codec": "h264",
            "videoEnabled": cfg.video_enabled,
            "audioEnabled": cfg.audio_enabled,
            "resolution": stream_res,
            "fps": stream_fps,
            "requestedResolution": cfg.resolution,
            "requestedFps": cfg.fps,
            "deviceName": self.device_name,
            "facing": cfg.facing,
            "width": width,
            "height": height,
            "rotation": rotation,
            "cameraReady": video_ready || audio_ready,
            "videoReady": video_ready,
            "audioReady": audio_ready,
            "streaming": consumers > 0 && video_ready && cfg.video_enabled,
            "consumers": consumers,
            "autoRotate": cfg.auto_rotate,
            "flipH": cfg.flip_h,
            "flipV": cfg.flip_v,
            "fitContain": cfg.fit_contain,
            "error": error,
            "native": true,
            "producerConnected": producer,
        })
    }

    async fn broadcast_status(&self) {
        let status = self.status_json().await;
        self.broadcast(Out::Text(status.to_string())).await;
    }

    async fn stop_capture_tasks(&self) {
        self.capture_gen.fetch_add(1, Ordering::SeqCst);
        let v = self.capture_video.lock().await.take();
        if let Some(h) = v {
            h.abort();
        }
        let a = self.capture_audio.lock().await.take();
        if let Some(h) = a {
            h.abort();
        }
        let mut st = self.status.lock().await;
        st.video_ready = false;
        st.audio_ready = false;
    }

    async fn restart_capture(self: &Arc<Self>) {
        self.stop_capture_tasks().await;
        {
            let mut st = self.status.lock().await;
            st.error.clear();
        }
        if self.external_producer.load(Ordering::SeqCst) {
            self.broadcast_status().await;
            return;
        }
        let cfg = self.config.lock().await.clone();
        let gen = self.capture_gen.load(Ordering::SeqCst);
        let (w, h) = size_for(&cfg.resolution);
        let label = resolution_label(w, h);
        {
            let mut st = self.status.lock().await;
            st.width = w;
            st.height = h;
            st.stream_resolution = label.to_string();
            st.stream_fps = cfg.fps.clamp(1, 60);
            st.rotation = if cfg.auto_rotate { cfg.rotation } else { cfg.rotation };
        }
        if cfg.video_enabled {
            let shared = self.clone();
            let task_cfg = cfg.clone();
            let handle = tokio::spawn(async move {
                run_video(shared, task_cfg, gen).await;
            });
            *self.capture_video.lock().await = Some(handle);
        }
        if cfg.audio_enabled {
            let shared = self.clone();
            let handle = tokio::spawn(async move {
                run_audio(shared, gen).await;
            });
            *self.capture_audio.lock().await = Some(handle);
        }
        self.broadcast_status().await;
    }

    async fn mark_video_ready(&self, gen: u64, w: u32, h: u32, fps: u32) {
        if self.capture_gen.load(Ordering::SeqCst) != gen {
            return;
        }
        let changed = {
            let mut st = self.status.lock().await;
            let changed = !st.video_ready;
            st.video_ready = true;
            st.width = w;
            st.height = h;
            st.stream_resolution = resolution_label(w, h).to_string();
            st.stream_fps = fps;
            changed
        };
        if changed {
            self.broadcast_status().await;
        }
    }

    async fn mark_audio_ready(&self, gen: u64) {
        if self.capture_gen.load(Ordering::SeqCst) != gen {
            return;
        }
        let changed = {
            let mut st = self.status.lock().await;
            let changed = !st.audio_ready;
            st.audio_ready = true;
            changed
        };
        if changed {
            self.broadcast_status().await;
        }
    }

    async fn set_error(&self, gen: u64, message: String) {
        if self.capture_gen.load(Ordering::SeqCst) != gen {
            return;
        }
        let changed = {
            let mut st = self.status.lock().await;
            let changed = st.error != message;
            st.error = message;
            changed
        };
        if changed {
            self.broadcast_status().await;
        }
    }
}

fn hostname() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "linux-server".into())
}

fn device_id() -> String {
    if let Ok(v) = std::env::var("CAMCORE_DEVICE_ID") {
        if !v.trim().is_empty() {
            return v.trim().to_string();
        }
    }
    std::fs::read_to_string("/etc/machine-id")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(hostname)
}

fn normalize_ip(ip: std::net::IpAddr) -> String {
    match ip {
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                v4.to_string()
            } else {
                v6.to_string()
            }
        }
        std::net::IpAddr::V4(v4) => v4.to_string(),
    }
}

fn local_ip_for(remote: SocketAddr) -> String {
    if let Ok(sock) = std::net::UdpSocket::bind("0.0.0.0:0") {
        if sock.connect(remote).is_ok() {
            if let Ok(addr) = sock.local_addr() {
                return normalize_ip(addr.ip());
            }
        }
    }
    "127.0.0.1".into()
}

fn size_for(resolution: &str) -> (u32, u32) {
    match resolution {
        "480p" => (854, 480),
        "720p" => (1280, 720),
        "1080p" => (1920, 1080),
        "2k" => (2560, 1440),
        "4k" => (3840, 2160),
        _ => (1280, 720),
    }
}

fn resolution_label(w: u32, h: u32) -> &'static str {
    let max_side = w.max(h);
    if max_side >= 3000 {
        "4k"
    } else if max_side >= 2000 {
        "2k"
    } else if max_side >= 1600 {
        "1080p"
    } else if max_side >= 1000 {
        "720p"
    } else {
        "480p"
    }
}

fn calculate_bitrate(width: u32, height: u32, fps: u32) -> u32 {
    let pixels = width as u64 * height as u64 * fps.clamp(1, 60) as u64;
    let bps = (pixels as f64 * 0.20) as u64;
    bps.clamp(2_000_000, 16_000_000) as u32
}

fn as_bool_value(v: Option<&Value>, default: bool) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().map(|x| x != 0).unwrap_or(default),
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "on" | "yes" => true,
            "false" | "0" | "off" | "no" => false,
            _ => default,
        },
        _ => default,
    }
}

/// Aplica um controle remoto; retorna true se a captura precisa ser reiniciada.
fn apply_control(cfg: &mut Config, msg: &Value) -> bool {
    let action = msg.get("action").and_then(|v| v.as_str()).unwrap_or("");
    let value = msg.get("value");
    match action {
        "resolution" => {
            let value = value.and_then(|v| v.as_str()).unwrap_or("");
            let normalized = match value {
                "480p" | "720p" | "1080p" | "2k" | "4k" => value,
                _ => return false,
            };
            if normalized != cfg.resolution {
                cfg.resolution = normalized.to_string();
                true
            } else {
                false
            }
        }
        "fps" => {
            let fps = match value {
                Some(Value::Number(n)) => n.as_u64().unwrap_or(cfg.fps as u64) as u32,
                Some(Value::String(s)) => s.trim().parse::<u32>().unwrap_or(cfg.fps),
                _ => cfg.fps,
            }
            .clamp(1, 60);
            if fps != cfg.fps {
                cfg.fps = fps;
                true
            } else {
                false
            }
        }
        "switch_camera" => {
            cfg.facing = if cfg.facing == "environment" {
                "user".into()
            } else {
                "environment".into()
            };
            false
        }
        "toggle_video" => {
            cfg.video_enabled = !cfg.video_enabled;
            true
        }
        "toggle_audio" => {
            cfg.audio_enabled = !cfg.audio_enabled;
            true
        }
        "auto_rotate" => {
            cfg.auto_rotate = as_bool_value(value, true);
            false
        }
        "flip_h" => {
            let next = as_bool_value(value, true);
            if next != cfg.flip_h {
                cfg.flip_h = next;
                true
            } else {
                false
            }
        }
        "flip_v" => {
            let next = as_bool_value(value, true);
            if next != cfg.flip_v {
                cfg.flip_v = next;
                true
            } else {
                false
            }
        }
        "fit" => {
            cfg.fit_contain = as_bool_value(value, true);
            false
        }
        "autofocus" => false,
        _ => false,
    }
}

/* --------------------------- Captura de vídeo -------------------------- */

fn video_device() -> Option<String> {
    if let Ok(value) = std::env::var("CAMCORE_VIDEO_DEVICE") {
        let value = value.trim().to_string();
        if value.is_empty() || value == "test" || value == "lavfi" {
            return None;
        }
        if std::path::Path::new(&value).exists() {
            return Some(value);
        }
    }
    if let Ok(value) = std::env::var("CAMCORE_VIDEO_SOURCE") {
        let value = value.trim().to_string();
        if value == "test" || value == "lavfi" {
            return None;
        }
        if std::path::Path::new(&value).exists() {
            return Some(value);
        }
    }
    if std::path::Path::new("/dev/video0").exists() {
        return Some("/dev/video0".into());
    }
    None
}

fn video_args(cfg: &Config, w: u32, h: u32, fps: u32, device: Option<&str>) -> Vec<String> {
    let mut args: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into()];
    match device {
        Some(dev) => {
            args.extend(
                [
                    "-f",
                    "v4l2",
                    "-video_size",
                    &format!("{w}x{h}"),
                    "-framerate",
                    &fps.to_string(),
                    "-i",
                    dev,
                ]
                .into_iter()
                .map(String::from),
            );
        }
        None => {
            args.extend(
                [
                    "-re",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("testsrc2=size={w}x{h}:rate={fps}"),
                ]
                .into_iter()
                .map(String::from),
            );
        }
    }

    let mut vf = vec![
        format!("scale={w}:{h}:force_original_aspect_ratio=decrease"),
        format!("pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black"),
        "setsar=1".to_string(),
    ];
    if cfg.flip_h {
        vf.push("hflip".into());
    }
    if cfg.flip_v {
        vf.push("vflip".into());
    }
    vf.push("format=yuv420p".into());
    let bitrate = calculate_bitrate(w, h, fps);
    let gop = fps.max(1);

    args.extend(
        [
            "-vf".into(),
            vf.join(","),
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "veryfast".into(),
            "-tune".into(),
            "zerolatency".into(),
            "-profile:v".into(),
            "baseline".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
            "-g".into(),
            gop.to_string(),
            "-keyint_min".into(),
            gop.to_string(),
            "-sc_threshold".into(),
            "0".into(),
            "-bf".into(),
            "0".into(),
            "-b:v".into(),
            bitrate.to_string(),
            "-maxrate".into(),
            bitrate.to_string(),
            "-bufsize".into(),
            (bitrate * 2).to_string(),
            "-x264-params".into(),
            "repeat-headers=1:aud=1".into(),
            "-f".into(),
            "h264".into(),
            "pipe:1".into(),
        ]
        .into_iter()
        .map(String::from)
        .collect::<Vec<String>>(),
    );
    args
}

async fn run_video(shared: Arc<Shared>, cfg: Config, gen: u64) {
    let (w, h) = size_for(&cfg.resolution);
    let fps = cfg.fps.clamp(1, 60);
    let device = video_device();
    let mut last_error: Option<String> = None;

    loop {
        if shared.capture_gen.load(Ordering::SeqCst) != gen {
            return;
        }
        let args = video_args(&cfg, w, h, fps, device.as_deref());
        let mut cmd = TokioCommand::new("ffmpeg");
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) => {
                let message = format!("ffmpeg não iniciou: {err}");
                if last_error.as_deref() != Some(message.as_str()) {
                    shared.set_error(gen, message.clone()).await;
                    last_error = Some(message);
                }
                if !sleep_guarded(&shared, gen, 2000).await {
                    return;
                }
                continue;
            }
        };
        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let stderr_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(err) = stderr.as_mut() {
                let mut chunk = [0u8; 2048];
                loop {
                    match err.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if buf.len() < 8192 {
                                buf.extend_from_slice(&chunk[..n]);
                            }
                        }
                    }
                }
            }
            String::from_utf8_lossy(&buf).to_string()
        });

        let mut splitter = AnnexBSplitter::new();
        let mut read_buf = vec![0u8; 64 * 1024];
        let mut read_failed = false;
        if let Some(out) = stdout.as_mut() {
            loop {
                if shared.capture_gen.load(Ordering::SeqCst) != gen {
                    return;
                }
                match out.read(&mut read_buf).await {
                    Ok(0) => break,
                    Ok(n) => {
                        let chunk = &read_buf[..n];
                        let mut frames: Vec<Vec<u8>> = Vec::new();
                        splitter.push(chunk, |au| frames.push(au));
                        for au in frames {
                            if shared.capture_gen.load(Ordering::SeqCst) != gen {
                                return;
                            }
                            let mut frame = Vec::with_capacity(1 + au.len());
                            frame.push(MEDIA_H264);
                            frame.extend_from_slice(&au);
                            shared.broadcast(Out::Binary(frame)).await;
                            shared.mark_video_ready(gen, w, h, fps).await;
                        }
                    }
                    Err(_) => {
                        read_failed = true;
                        break;
                    }
                }
            }
        }
        drop(stdout);
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.shutdown().await;
        }
        let _ = tokio::time::timeout(Duration::from_millis(1000), child.wait()).await;
        let _ = child.start_kill();
        let _ = child.kill().await;
        let _ = child.wait().await;
        let stderr_text = stderr_task.await.unwrap_or_default();
        if shared.capture_gen.load(Ordering::SeqCst) != gen {
            return;
        }
        let summary = stderr_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" | ");
        let message = if summary.is_empty() {
            if read_failed {
                "falha ao ler a saída do ffmpeg".to_string()
            } else {
                "captura de vídeo encerrada; reiniciando...".to_string()
            }
        } else {
            format!("ffmpeg vídeo: {summary}")
        };
        if last_error.as_deref() != Some(message.as_str()) {
            shared.set_error(gen, message.clone()).await;
            last_error = Some(message);
        }
        if !sleep_guarded(&shared, gen, 1500).await {
            return;
        }
    }
}

async fn sleep_guarded(shared: &Arc<Shared>, gen: u64, ms: u64) -> bool {
    let steps = (ms / 100).max(1);
    for _ in 0..steps {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if shared.capture_gen.load(Ordering::SeqCst) != gen {
            return false;
        }
    }
    true
}

/* ------------------------------ Áudio PCM ------------------------------ */

fn audio_input_args() -> Vec<String> {
    let value = std::env::var("CAMCORE_AUDIO_INPUT").unwrap_or_default();
    let value = value.trim();
    if value.is_empty() || value.eq_ignore_ascii_case("silence") || value.eq_ignore_ascii_case("anullsrc") {
        return [
            "-re",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=48000:cl=mono",
        ]
        .into_iter()
        .map(String::from)
        .collect();
    }
    if let Some(rest) = value.strip_prefix("lavfi:") {
        return ["-re", "-f", "lavfi", "-i", rest]
            .into_iter()
            .map(String::from)
            .collect();
    }
    if value.eq_ignore_ascii_case("pulse") || value.eq_ignore_ascii_case("pulseaudio") {
        return ["-f", "pulse", "-i", "default"]
            .into_iter()
            .map(String::from)
            .collect();
    }
    if value.eq_ignore_ascii_case("alsa") {
        return ["-f", "alsa", "-i", "default"]
            .into_iter()
            .map(String::from)
            .collect();
    }
    vec!["-f".to_string(), "alsa".to_string(), "-i".to_string(), value.to_string()]
}

async fn run_audio(shared: Arc<Shared>, gen: u64) {
    let mut last_error: Option<String> = None;
    loop {
        if shared.capture_gen.load(Ordering::SeqCst) != gen {
            return;
        }
        let mut args: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into()];
        args.extend(audio_input_args());
        args.extend(
            [
                "-ac", "1", "-ar", "48000", "-f", "s16le", "pipe:1",
            ]
            .into_iter()
            .map(String::from),
        );
        let mut cmd = TokioCommand::new("ffmpeg");
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(err) => {
                let message = format!("ffmpeg áudio não iniciou: {err}");
                if last_error.as_deref() != Some(message.as_str()) {
                    shared.set_error(gen, message.clone()).await;
                    last_error = Some(message);
                }
                if !sleep_guarded(&shared, gen, 2000).await {
                    return;
                }
                continue;
            }
        };
        let mut stdout = child.stdout.take();
        let mut stderr = child.stderr.take();
        let stderr_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(err) = stderr.as_mut() {
                let mut chunk = [0u8; 2048];
                loop {
                    match err.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if buf.len() < 8192 {
                                buf.extend_from_slice(&chunk[..n]);
                            }
                        }
                    }
                }
            }
            String::from_utf8_lossy(&buf).to_string()
        });

        // 20 ms de PCM mono 16-bit 48 kHz = 1920 bytes (mantém latência baixa).
        let mut read_buf = vec![0u8; 3840];
        let mut chunk_buf: Vec<u8> = Vec::new();
        let mut read_failed = false;
        if let Some(out) = stdout.as_mut() {
            loop {
                if shared.capture_gen.load(Ordering::SeqCst) != gen {
                    return;
                }
                match out.read(&mut read_buf).await {
                    Ok(0) => break,
                    Ok(n) => {
                        chunk_buf.extend_from_slice(&read_buf[..n]);
                        while chunk_buf.len() >= 1920 {
                            let chunk: Vec<u8> = chunk_buf.drain(..1920).collect();
                            if shared.capture_gen.load(Ordering::SeqCst) != gen {
                                return;
                            }
                            let mut frame = Vec::with_capacity(1 + chunk.len());
                            frame.push(MEDIA_AUDIO);
                            frame.extend_from_slice(&chunk);
                            shared.broadcast(Out::Binary(frame)).await;
                            shared.mark_audio_ready(gen).await;
                        }
                    }
                    Err(_) => {
                        read_failed = true;
                        break;
                    }
                }
            }
        }
        drop(stdout);
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.shutdown().await;
        }
        let _ = tokio::time::timeout(Duration::from_millis(1000), child.wait()).await;
        let _ = child.start_kill();
        let _ = child.kill().await;
        let _ = child.wait().await;
        let stderr_text = stderr_task.await.unwrap_or_default();
        if shared.capture_gen.load(Ordering::SeqCst) != gen {
            return;
        }
        let summary = stderr_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" | ");
        let message = if summary.is_empty() {
            if read_failed {
                "falha ao ler o áudio do ffmpeg".to_string()
            } else {
                "captura de áudio encerrada; reiniciando...".to_string()
            }
        } else {
            format!("ffmpeg áudio: {summary}")
        };
        if last_error.as_deref() != Some(message.as_str()) {
            shared.set_error(gen, message.clone()).await;
            last_error = Some(message);
        }
        if !sleep_guarded(&shared, gen, 1500).await {
            return;
        }
    }
}

/* ------------------- Agrupamento Annex-B em Access Units ------------------ */

struct AnnexBSplitter {
    buf: Vec<u8>,
    current: Vec<u8>,
    current_has_vcl: bool,
    pending: Vec<Vec<u8>>,
}

impl AnnexBSplitter {
    fn new() -> Self {
        AnnexBSplitter {
            buf: Vec::new(),
            current: Vec::new(),
            current_has_vcl: false,
            pending: Vec::new(),
        }
    }

    fn push(&mut self, data: &[u8], mut emit: impl FnMut(Vec<u8>)) {
        if self.buf.len() + data.len() > 8 * 1024 * 1024 {
            self.buf.clear();
            self.current.clear();
            self.current_has_vcl = false;
            self.pending.clear();
        }
        self.buf.extend_from_slice(data);
        loop {
            let Some((start, sc_len)) = find_start_code(&self.buf, 0) else {
                // Mantém apenas um possível prefixo de start code (até 3 bytes).
                if self.buf.len() > 3 {
                    let keep_from = self.buf.len() - 3;
                    self.buf.drain(..keep_from);
                }
                break;
            };
            if start > 0 {
                self.buf.drain(..start);
            }
            let Some((next_start, _)) = find_start_code(&self.buf, sc_len) else {
                break;
            };
            let nal = self.buf[sc_len..next_start].to_vec();
            self.buf.drain(..next_start);
            if nal.is_empty() {
                continue;
            }
            self.process_nal(nal, &mut emit);
        }
    }

    fn process_nal(&mut self, nal: Vec<u8>, emit: &mut impl FnMut(Vec<u8>)) {
        let nal_type = nal[0] & 0x1f;
        let mut normalized = Vec::with_capacity(4 + nal.len());
        normalized.extend_from_slice(&[0, 0, 0, 1]);
        normalized.extend_from_slice(&nal);

        let is_vcl = (1..=5).contains(&nal_type);
        if nal_type == 9 {
            // Access Unit Delimiter inicia uma nova AU.
            self.flush_current(emit);
            self.current.extend_from_slice(&normalized);
            return;
        }
        if is_vcl {
            let first_mb_is_zero = first_slice_in_picture(&nal);
            if first_mb_is_zero && self.current_has_vcl {
                self.flush_current(emit);
                for item in self.pending.drain(..) {
                    self.current.extend_from_slice(&item);
                }
            } else if !self.current_has_vcl && !self.pending.is_empty() {
                for item in self.pending.drain(..) {
                    self.current.extend_from_slice(&item);
                }
            }
            self.current.extend_from_slice(&normalized);
            self.current_has_vcl = true;
        } else if self.current_has_vcl {
            self.pending.push(normalized);
        } else {
            self.current.extend_from_slice(&normalized);
        }
    }

    fn flush_current(&mut self, emit: &mut impl FnMut(Vec<u8>)) {
        if !self.current.is_empty() {
            let au = std::mem::take(&mut self.current);
            emit(au);
        }
        self.current_has_vcl = false;
    }
}

/// Procura 00 00 01 (ou 00 00 00 01) a partir de `from`.
/// Retorna (offset do início do start code, tamanho: 3 ou 4).
fn find_start_code(data: &[u8], from: usize) -> Option<(usize, usize)> {
    let len = data.len();
    if len < 3 || from + 3 > len {
        return None;
    }
    let mut i = from;
    while i + 2 < len {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            if i > from && data[i - 1] == 0 {
                return Some((i - 1, 4));
            }
            return Some((i, 3));
        }
        i += 1;
    }
    None
}

/// Lê first_mb_in_slice (ue(v)) do RBSP do NAL para saber se inicia um quadro.
fn first_slice_in_picture(nal: &[u8]) -> bool {
    if nal.len() < 2 {
        return false;
    }
    let rbsp = &nal[1..];
    let mut bit_pos = 0usize;
    // ue(v): conta zeros à esquerda até o primeiro 1.
    let mut leading_zeros = 0u32;
    loop {
        if bit_pos >= rbsp.len() * 8 {
            return false;
        }
        let bit = (rbsp[bit_pos / 8] >> (7 - (bit_pos % 8))) & 1;
        bit_pos += 1;
        if bit == 1 {
            break;
        }
        leading_zeros += 1;
        if leading_zeros > 31 {
            return false;
        }
    }
    // Código ue(v) = 2^leading_zeros - 1 + sufixo; zero somente se leading_zeros == 0 e sufixo == 0.
    if leading_zeros == 0 {
        // Lê 0 bits de sufixo? Não: com 1 bit de prefixo '1' e 0 bits restantes, o valor é 0.
        return true;
    }
    false
}

/* ---------------------------- WebSocket ---------------------------- */

async fn ws_handler(
    State(shared): State<Arc<Shared>>,
    Query(params): Query<HashMap<String, String>>,
    ws: WebSocketUpgrade,
) -> Response {
    let is_producer = params
        .get("role")
        .map(|r| r == "producer")
        .unwrap_or(false);
    ws.on_upgrade(move |socket| handle_socket(socket, shared, is_producer))
}

async fn handle_socket(socket: WebSocket, shared: Arc<Shared>, is_producer: bool) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<Out>();
    let writer = tokio::spawn(async move {
        while let Some(out) = rx.recv().await {
            let msg = match out {
                Out::Text(text) => WsMessage::Text(text.into()),
                Out::Binary(bin) => WsMessage::Binary(bin.into()),
            };
            if sink.send(msg).await.is_err() {
                break;
            }
        }
    });

    if is_producer {
        shared.external_producer.store(true, Ordering::SeqCst);
        {
            let mut st = shared.status.lock().await;
            st.producer_connected = true;
        }
        shared.stop_capture_tasks().await;
        shared.broadcast_status().await;
    } else {
        let id = shared.next_client.fetch_add(1, Ordering::SeqCst);
        shared.hub.lock().await.insert(id, tx.clone());
        let producer_connected = shared.status.lock().await.producer_connected;
        let hello = json!({
            "type": "server_hello",
            "app": APP_NAME,
            "protocol": PROTOCOL_VERSION,
            "version": APP_VERSION,
            "deviceName": shared.device_name,
            "producerConnected": producer_connected,
        });
        let _ = tx.send(Out::Text(hello.to_string()));
        let status = shared.status_json().await;
        let _ = tx.send(Out::Text(status.to_string()));
        shared.broadcast_status().await;

        handle_consumer_loop(&shared, &mut stream, id).await;
        shared.hub.lock().await.remove(&id);
        shared.broadcast_status().await;
        writer.abort();
        return;
    }

    // Produtor: retransmite texto/binário aos consumidores.
    while let Some(Ok(msg)) = stream.next().await {
        match msg {
            WsMessage::Text(text) => {
                let text_str = text.as_str();
                if let Ok(value) = serde_json::from_str::<Value>(text_str) {
                    if value.get("type").and_then(|v| v.as_str()) == Some("shutdown_session") {
                        shared.broadcast(Out::Text(text_str.to_string())).await;
                        request_shutdown(&shared).await;
                        break;
                    }
                }
                shared.broadcast(Out::Text(text_str.to_string())).await;
            }
            WsMessage::Binary(bin) => {
                shared.broadcast(Out::Binary(bin.to_vec())).await;
            }
            WsMessage::Close(_) => break,
            _ => {}
        }
    }
    {
        let mut st = shared.status.lock().await;
        st.producer_connected = false;
    }
    shared.external_producer.store(false, Ordering::SeqCst);
    writer.abort();
    shared.restart_capture().await;
}

async fn handle_consumer_loop(
    shared: &Arc<Shared>,
    stream: &mut futures_util::stream::SplitStream<WebSocket>,
    id: u64,
) {
    while let Some(Ok(msg)) = stream.next().await {
        match msg {
            WsMessage::Text(text) => {
                handle_consumer_text(shared, id, text.as_str()).await;
            }
            WsMessage::Close(_) => break,
            _ => {}
        }
    }
}

async fn handle_consumer_text(shared: &Arc<Shared>, id: u64, text: &str) {
    let Ok(msg) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let msg_type = msg.get("type").and_then(|v| v.as_str()).unwrap_or("");
    match msg_type {
        "control" => {
            let restart = {
                let mut cfg = shared.config.lock().await;
                apply_control(&mut cfg, &msg)
            };
            if restart {
                shared.restart_capture().await;
            } else {
                shared.broadcast_status().await;
            }
        }
        "consumer_hello" => {
            shared.broadcast_status().await;
        }
        "ping" => {
            shared
                .send_to(id, Out::Text(json!({"type": "pong"}).to_string()))
                .await;
        }
        "shutdown_session" => {
            shared.broadcast(Out::Text(text.to_string())).await;
            request_shutdown(shared).await;
        }
        _ => {}
    }
}

async fn request_shutdown(shared: &Arc<Shared>) {
    let _ = shared;
    tokio::spawn(async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        std::process::exit(0);
    });
}

/* ----------------------- Descoberta UDP (8766) ----------------------- */

async fn discovery_loop(shared: Arc<Shared>, port: u16) {
    let socket = match Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("[descoberta] socket inválido: {err}");
            return;
        }
    };
    let _ = socket.set_reuse_address(true);
    let _ = socket.set_broadcast(true);
    if let Err(err) = socket.bind(&SocketAddr::from(([0, 0, 0, 0], port)).into()) {
        eprintln!("[descoberta] não foi possível abrir UDP {port}: {err}");
        return;
    }
    if let Err(err) = socket.set_nonblocking(true) {
        eprintln!("[descoberta] não foi possível configurar UDP: {err}");
        return;
    }
    let std_socket: std::net::UdpSocket = socket.into();
    let udp = match tokio::net::UdpSocket::from_std(std_socket) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("[descoberta] falha ao registrar socket: {err}");
            return;
        }
    };
    eprintln!("[descoberta] respondendo em UDP 0.0.0.0:{port}");
    let mut buf = [0u8; 2048];
    loop {
        let (n, from) = match udp.recv_from(&mut buf).await {
            Ok(v) => v,
            Err(err) => {
                eprintln!("[descoberta] erro de recepção: {err}");
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        let Ok(text) = std::str::from_utf8(&buf[..n]) else {
            continue;
        };
        let Ok(msg) = serde_json::from_str::<Value>(text) else {
            continue;
        };
        if msg.get("magic").and_then(|v| v.as_str()) != Some("camcore") {
            continue;
        }
        if msg.get("type").and_then(|v| v.as_str()) != Some("discover") {
            continue;
        }
        let ip = local_ip_for(from);
        let offer = json!({
            "magic": "camcore",
            "type": "offer",
            "name": shared.device_name,
            "deviceId": shared.device_id,
            "ip": ip,
            "port": shared.ws_port,
            "version": PROTOCOL_VERSION,
        });
        let data = offer.to_string();
        let _ = udp.send_to(data.as_bytes(), from).await;
    }
}

#[tokio::main]
async fn main() {
    let ws_port: u16 = std::env::var("CAMCORE_WS_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_WS_PORT);
    let discovery_port: u16 = std::env::var("CAMCORE_DISCOVERY_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_DISCOVERY_PORT);
    let device_name = std::env::var("CAMCORE_DEVICE_NAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(hostname);

    let shared = Arc::new(Shared {
        hub: Mutex::new(HashMap::new()),
        next_client: AtomicU64::new(1),
        config: Mutex::new(Config::default()),
        status: Mutex::new(Status {
            video_ready: false,
            audio_ready: false,
            width: 1280,
            height: 720,
            rotation: 0,
            stream_resolution: "720p".into(),
            stream_fps: 30,
            error: String::new(),
            producer_connected: false,
        }),
        device_name: device_name.clone(),
        device_id: device_id(),
        ws_port,
        capture_video: Mutex::new(None),
        capture_audio: Mutex::new(None),
        capture_gen: AtomicU64::new(1),
        external_producer: AtomicBool::new(false),
    });

    // Servidor WebSocket.
    let app = Router::new()
        .route("/", get(ws_handler))
        .route("/ws", get(ws_handler))
        .fallback(ws_handler)
        .with_state(shared.clone());
    let bind_addr = SocketAddr::from(([0, 0, 0, 0], ws_port));
    let listener = match tokio::net::TcpListener::bind(bind_addr).await {
        Ok(l) => l,
        Err(err) => {
            eprintln!("[servidor] não foi possível abrir ws://0.0.0.0:{ws_port}: {err}");
            std::process::exit(1);
        }
    };
    eprintln!(
        "Camcore Server V{APP_VERSION} (Rust) • {} • ws://0.0.0.0:{ws_port}",
        device_name
    );

    // Descoberta UDP.
    {
        let disc_shared = shared.clone();
        tokio::spawn(async move {
            discovery_loop(disc_shared, discovery_port).await;
        });
    }

    // Captura local (V4L2 ou fonte de teste) + áudio.
    shared.restart_capture().await;

    // Envia status periodicamente (1 s).
    {
        let tick_shared = shared.clone();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(Duration::from_secs(1));
            ticker.tick().await;
            loop {
                ticker.tick().await;
                tick_shared.broadcast_status().await;
            }
        });
    }

    if let Err(err) = axum::serve(listener, app).await {
        eprintln!("[servidor] erro: {err}");
        std::process::exit(1);
    }
}
