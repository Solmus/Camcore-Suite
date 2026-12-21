use std::process::{Command as StdCommand, Stdio as StdStdio};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command as TokioCommand;
use tokio::sync::mpsc;

pub const H264_START_CODE: [u8; 3] = [0x00, 0x00, 0x01];

#[derive(Debug)]
pub enum FfmpegEvent {
    VirtualCamExit { gen: u64, message: String },
    PreviewExit { gen: u64 },
    PreviewJpeg { gen: u64, data: Vec<u8> },
}

pub fn jpeg_size(buffer: &[u8]) -> Option<(u32, u32)> {
    if buffer.len() < 4 || buffer[0] != 0xff || buffer[1] != 0xd8 {
        return None;
    }
    let mut i = 2usize;
    while i + 9 < buffer.len() {
        if buffer[i] != 0xff {
            i += 1;
            continue;
        }
        let marker = buffer[i + 1];
        if marker == 0xd8 || marker == 0xd9 {
            i += 2;
            continue;
        }
        if i + 3 >= buffer.len() {
            break;
        }
        let length = u16::from_be_bytes([buffer[i + 2], buffer[i + 3]]) as usize;
        if length < 2 {
            break;
        }
        if (0xc0..=0xc3).contains(&marker) && i + 8 < buffer.len() {
            let height = u16::from_be_bytes([buffer[i + 5], buffer[i + 6]]) as u32;
            let width = u16::from_be_bytes([buffer[i + 7], buffer[i + 8]]) as u32;
            return Some((width, height));
        }
        i += 2 + length;
    }
    None
}

pub fn h264_has_idr(buf: &[u8]) -> bool {
    let mut pos = 0usize;
    while pos + 4 <= buf.len() {
        let Some(rel) = find_start_code(&buf[pos..]) else {
            return false;
        };
        let nal_pos = pos + rel.0 + rel.1;
        if nal_pos >= buf.len() {
            return false;
        }
        if (buf[nal_pos] & 0x1f) == 5 {
            return true;
        }
        pos = nal_pos;
    }
    false
}

/// Retorna (offset do 0x00 0x00 0x01, tamanho do start code: 3 ou 4).
pub fn find_start_code(data: &[u8]) -> Option<(usize, usize)> {
    let len = data.len();
    if len < 3 {
        return None;
    }
    let mut i = 0usize;
    while i + 2 < len {
        if data[i] == 0 && data[i + 1] == 0 && data[i + 2] == 1 {
            return Some((if i > 0 && data[i - 1] == 0 { i - 1 } else { i }, if i > 0 && data[i - 1] == 0 { 4 } else { 3 }));
        }
        i += 1;
    }
    None
}

pub fn extract_jpegs(buffer: &mut Vec<u8>, chunk: &[u8], mut on_jpeg: impl FnMut(Vec<u8>)) {
    if buffer.len() + chunk.len() > 4 * 1024 * 1024 {
        buffer.clear();
    }
    buffer.extend_from_slice(chunk);
    let mut guard = 0;
    loop {
        if guard > 64 {
            break;
        }
        guard += 1;
        let Some(start) = find_subslice(buffer, &[0xff, 0xd8]) else {
            if buffer.len() > 2 {
                let keep = buffer.len() - 1;
                buffer.drain(..keep);
            }
            break;
        };
        if start > 0 {
            buffer.drain(..start);
        }
        if buffer.len() < 4 {
            break;
        }
        let Some(end_rel) = find_subslice(&buffer[2..], &[0xff, 0xd9]) else {
            break;
        };
        let end = 2 + end_rel + 2;
        let jpeg = buffer[..end].to_vec();
        buffer.drain(..end);
        on_jpeg(jpeg);
    }
    if buffer.len() > 3 * 1024 * 1024 {
        buffer.clear();
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

pub fn get_virtual_cam_format(device: &str) -> Option<(u32, u32)> {
    let out = StdCommand::new("v4l2-ctl")
        .args(["-d", device, "--get-fmt-video"])
        .stderr(StdStdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if line.contains("Width/Height") {
            let value = line.split(':').nth(1)?.trim();
            let mut parts = value.split('/');
            let w: u32 = parts.next()?.trim().parse().ok()?;
            let h: u32 = parts.next()?.trim().parse().ok()?;
            if w > 0 && h > 0 {
                return Some((w, h));
            }
        }
    }
    None
}

pub fn try_set_virtual_cam_format(device: &str, width: u32, height: u32) -> bool {
    StdCommand::new("v4l2-ctl")
        .args([
            "-d",
            device,
            "--set-fmt-video",
            &format!("width={width},height={height},pixelformat=YU12"),
        ])
        .stderr(StdStdio::null())
        .stdout(StdStdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn choose_fixed_virtual_cam_size(device: &str, last_video_size: Option<(u32, u32)>, current_target: Option<(u32, u32)>) -> (u32, u32) {
    if let Some((w, h)) = current_target {
        if w > 0 && h > 0 {
            return (w, h);
        }
    }
    let desired = last_video_size
        .filter(|(w, h)| *w > 0 && *h > 0)
        .unwrap_or((1280, 720));
    if try_set_virtual_cam_format(device, desired.0, desired.1) {
        return desired;
    }
    if let Some(current) = get_virtual_cam_format(device) {
        return current;
    }
    desired
}

fn virtual_cam_args(kind: &str, target_w: u32, target_h: u32, device: &str) -> Vec<String> {
    let scale = format!(
        "scale={target_w}:{target_h}:force_original_aspect_ratio=decrease,pad={target_w}:{target_h}:(ow-iw)/2:(oh-ih)/2:color=black,setsar=1,format=yuv420p"
    );
    let input_args: Vec<&str> = if kind == "mjpeg" {
        vec!["-threads", "1", "-f", "mjpeg", "-framerate", "30", "-i", "pipe:0"]
    } else {
        vec!["-threads", "1", "-flags", "low_delay", "-f", "h264", "-framerate", "30", "-i", "pipe:0"]
    };
    let mut args: Vec<String> = vec!["-hide_banner".into(), "-loglevel".into(), "error".into()];
    args.extend(input_args.into_iter().map(String::from));
    args.extend([
        "-fps_mode".into(),
        "passthrough".into(),
        "-vf".into(),
        scale,
        "-f".into(),
        "v4l2".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        device.into(),
    ]);
    args
}

pub fn spawn_virtual_cam(
    device: String,
    target_w: u32,
    target_h: u32,
    kind: String,
    gen: u64,
    events: mpsc::UnboundedSender<FfmpegEvent>,
) -> Result<mpsc::Sender<Vec<u8>>, String> {
    let args = virtual_cam_args(&kind, target_w, target_h, &device);
    let mut child = TokioCommand::new("ffmpeg")
        .args(&args)
        .stdin(StdStdio::piped())
        .stdout(StdStdio::null())
        .stderr(StdStdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("ffmpeg não iniciou: {e}"))?;

    let mut stdin = child.stdin.take();
    let mut stderr = child.stderr.take();
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(16);

    tokio::spawn(async move {
        let mut stderr_buf = String::new();
        let mut stdin_closed = false;
        let mut stop = false;
        loop {
            if stop {
                break;
            }
            tokio::select! {
                frame = rx.recv() => {
                    match frame {
                        Some(data) => {
                            if let Some(si) = stdin.as_mut() {
                                if si.write_all(&data).await.is_err() {
                                    break;
                                }
                                if si.flush().await.is_err() {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                        None => {
                            stdin_closed = true;
                            if let Some(mut si) = stdin.take() {
                                let _ = si.shutdown().await;
                            }
                            // Dá um instante para o ffmpeg encerrar sozinho.
                            let _ = tokio::time::timeout(Duration::from_millis(250), child.wait()).await;
                            stop = true;
                            break;
                        }
                    }
                }
                read_res = async {
                    if let Some(err) = stderr.as_mut() {
                        let mut buf = [0u8; 512];
                        match err.read(&mut buf).await {
                            Ok(0) | Err(_) => None,
                            Ok(n) => Some(String::from_utf8_lossy(&buf[..n]).to_string()),
                        }
                    } else {
                        futures_util::future::pending::<Option<String>>().await
                    }
                }, if stderr.is_some() => {
                    if let Some(chunk) = read_res {
                        stderr_buf.push_str(&chunk);
                        if stderr_buf.len() > 2000 {
                            let cut = stderr_buf.len() - 2000;
                            let cut = stderr_buf.char_indices().find(|(i, _)| *i >= cut).map(|(i, _)| i).unwrap_or(0);
                            stderr_buf.drain(..cut);
                        }
                    } else {
                        stderr = None;
                    }
                }
                status = child.wait() => {
                    let _ = status;
                    stop = true;
                    break;
                }
            }
        }
        if !stop {
            let _ = child.start_kill();
        }
        let _ = child.kill().await;
        let _ = child.wait().await;
        let mut message = String::new();
        let lines: Vec<&str> = stderr_buf.lines().filter(|l| !l.trim().is_empty()).collect();
        if !lines.is_empty() {
            message = lines[lines.len().saturating_sub(2)..].join(" | ");
        }
        if stdin_closed {
            message = if message.is_empty() { "ffmpeg parou; reiniciando...".into() } else { format!("ffmpeg parou: {message}") };
        }
        let _ = events.send(FfmpegEvent::VirtualCamExit { gen, message });
    });

    Ok(tx)
}

pub fn spawn_preview(
    gen: u64,
    events: mpsc::UnboundedSender<FfmpegEvent>,
) -> Result<mpsc::Sender<Vec<u8>>, String> {
    let args = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-threads",
        "1",
        "-flags",
        "low_delay",
        "-f",
        "h264",
        "-framerate",
        "30",
        "-i",
        "pipe:0",
        "-vf",
        "fps=30,scale=1280:1280:force_original_aspect_ratio=decrease:force_divisible_by=2,format=yuvj420p",
        "-c:v",
        "mjpeg",
        "-q:v",
        "2",
        "-flush_packets",
        "1",
        "-f",
        "mjpeg",
        "pipe:1",
    ];
    let mut child = TokioCommand::new("ffmpeg")
        .args(args)
        .stdin(StdStdio::piped())
        .stdout(StdStdio::piped())
        .stderr(StdStdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("preview ffmpeg não iniciou: {e}"))?;
    let mut stdin = child.stdin.take();
    let mut stdout = child.stdout.take();
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(32);

    tokio::spawn(async move {
        let mut jpeg_buf: Vec<u8> = Vec::new();
        let mut read_buf = vec![0u8; 16384];
        loop {
            tokio::select! {
                frame = rx.recv() => {
                    match frame {
                        Some(data) => {
                            if let Some(si) = stdin.as_mut() {
                                if si.write_all(&data).await.is_err() {
                                    break;
                                }
                                if si.flush().await.is_err() {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                        None => {
                            if let Some(mut si) = stdin.take() {
                                let _ = si.shutdown().await;
                            }
                            break;
                        }
                    }
                }
                read_res = async {
                    if let Some(out) = stdout.as_mut() {
                        match out.read(&mut read_buf).await {
                            Ok(0) | Err(_) => None,
                            Ok(n) => Some(n),
                        }
                    } else {
                        futures_util::future::pending::<Option<usize>>().await
                    }
                }, if stdout.is_some() => {
                    match read_res {
                        Some(n) => {
                            let chunk = read_buf[..n].to_vec();
                            extract_jpegs(&mut jpeg_buf, &chunk, |jpeg| {
                                let _ = events.send(FfmpegEvent::PreviewJpeg { gen, data: jpeg });
                            });
                        }
                        None => {
                            stdout = None;
                            break;
                        }
                    }
                }
            }
        }
        let _ = child.kill().await;
        let _ = child.wait().await;
        let _ = events.send(FfmpegEvent::PreviewExit { gen });
    });

    Ok(tx)
}
