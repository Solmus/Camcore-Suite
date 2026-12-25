use std::collections::VecDeque;
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::Duration;

/// Player PCM s16le 48 kHz mono leve, rodando fora da thread da UI.
/// Usa o primeiro backend disponível (PipeWire, PulseAudio, ALSA ou ffplay)
/// com fila curta e descarte do áudio atrasado para manter a latência baixa.
#[derive(Clone)]
pub struct AudioPlayer {
    inner: Arc<AudioInner>,
}

struct AudioInner {
    queue: Mutex<VecDeque<Vec<u8>>>,
    cv: Condvar,
    volume: AtomicU8,
    muted: AtomicBool,
}

/// Mantém no máximo ~43 ms de PCM em espera (48 kHz mono s16le = 96 KB/s).
/// Se a rede/player atrasar, os blocos antigos são descartados em vez de
/// acumular meio segundo ou mais de atraso entre a fala e a reprodução.
const MAX_QUEUE_BYTES: usize = 4096;

impl AudioPlayer {
    pub fn new() -> Self {
        let inner = Arc::new(AudioInner {
            queue: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
            volume: AtomicU8::new(100),
            muted: AtomicBool::new(false),
        });
        let thread_inner = inner.clone();
        thread::Builder::new()
            .name("camcore-audio".into())
            .spawn(move || audio_loop(thread_inner))
            .ok();
        Self { inner }
    }

    pub fn enqueue_pcm(&self, pcm: Vec<u8>) {
        if pcm.is_empty() {
            return;
        }
        let mut queue = match self.inner.queue.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        let mut total: usize = queue.iter().map(Vec::len).sum();
        while total + pcm.len() > MAX_QUEUE_BYTES {
            if let Some(old) = queue.pop_front() {
                total = total.saturating_sub(old.len());
            } else {
                break;
            }
        }
        if pcm.len() > MAX_QUEUE_BYTES {
            // Mantém apenas a parte mais recente, alinhada a amostra de 16 bits.
            let keep = MAX_QUEUE_BYTES & !1;
            let start = (pcm.len() - keep) & !1;
            queue.push_back(pcm[start..].to_vec());
        } else {
            queue.push_back(pcm);
        }
        self.inner.cv.notify_one();
    }

    pub fn set_volume(&self, value: u8) {
        self.inner.volume.store(value.min(100), Ordering::Relaxed);
    }

    pub fn set_muted(&self, muted: bool) {
        self.inner.muted.store(muted, Ordering::Relaxed);
    }
}

#[cfg(target_os = "linux")]
fn shrink_pipe(fd: i32) {
    // F_SETPIPE_SZ: limita o buffer do pipe do player a um página (4 KiB,
    // ~21 ms de PCM mono 48 kHz) para o player não ler muito à frente.
    const F_SETPIPE_SZ: i32 = 1031;
    unsafe extern "C" {
        fn fcntl(fd: i32, cmd: i32, ...) -> i32;
    }
    unsafe {
        let _ = fcntl(fd, F_SETPIPE_SZ, 4096);
    }
}

#[cfg(not(target_os = "linux"))]
fn shrink_pipe(_fd: i32) {}

fn spawn_player(index: usize) -> Option<Child> {
    let programs: [(&str, &[&str]); 4] = [
        (
            "pw-play",
            &[
                "--raw",
                "--rate=48000",
                "--channels=1",
                "--format=s16",
                "--latency=20ms",
                "--quality=0",
                "-",
            ],
        ),
        (
            "paplay",
            &[
                "--raw",
                "--format=s16le",
                "--rate=48000",
                "--channels=1",
                "--latency-msec=20",
                "--process-time-msec=10",
                "--client-name=camcore-client",
                "--stream-name=camcore-client",
            ],
        ),
        (
            "aplay",
            &[
                "-q", "-t", "raw", "-f", "S16_LE", "-r", "48000", "-c", "1", "-",
            ],
        ),
        (
            "ffplay",
            &[
                "-hide_banner",
                "-loglevel",
                "error",
                "-fflags",
                "nobuffer",
                "-flags",
                "low_delay",
                "-probesize",
                "32",
                "-analyzeduration",
                "0",
                "-f",
                "s16le",
                "-ar",
                "48000",
                "-ac",
                "1",
                "-nodisp",
                "-autoexit",
                "-i",
                "pipe:0",
            ],
        ),
    ];
    let (program, args) = programs[index % programs.len()];
    let child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    #[cfg(unix)]
    if let Some(stdin) = child.stdin.as_ref() {
        use std::os::unix::io::AsRawFd;
        shrink_pipe(stdin.as_raw_fd());
    }
    Some(child)
}

fn audio_loop(inner: Arc<AudioInner>) {
    let mut candidate = 0usize;
    let mut child: Option<Child> = None;

    loop {
        let chunk = {
            let mut queue = match inner.queue.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            while queue.is_empty() {
                queue = match inner.cv.wait(queue) {
                    Ok(g) => g,
                    Err(poisoned) => poisoned.into_inner(),
                };
            }
            queue.pop_front()
        };
        let Some(mut chunk) = chunk else {
            continue;
        };

        if child.is_none() {
            child = spawn_player(candidate);
            if child.is_none() {
                candidate = (candidate + 1) % 4;
                thread::sleep(Duration::from_millis(80));
                continue;
            }
        }

        let vol = inner.volume.load(Ordering::Relaxed) as f32 / 100.0;
        let silent = inner.muted.load(Ordering::Relaxed) || vol <= 0.0;
        if silent {
            for sample in chunk.chunks_exact_mut(2) {
                sample[0] = 0;
                sample[1] = 0;
            }
        } else if (vol - 1.0).abs() > 0.005 {
            for sample in chunk.chunks_exact_mut(2) {
                let s = i16::from_le_bytes([sample[0], sample[1]]) as f32 * vol;
                let s = s.max(i16::MIN as f32).min(i16::MAX as f32) as i16;
                let bytes = s.to_le_bytes();
                sample[0] = bytes[0];
                sample[1] = bytes[1];
            }
        }

        let mut write_failed = false;
        if let Some(proc) = child.as_mut() {
            if let Some(stdin) = proc.stdin.as_mut() {
                if stdin.write_all(&chunk).is_err() {
                    write_failed = true;
                }
            } else {
                write_failed = true;
            }
            if !write_failed {
                // Detecta processos que morreram (ex.: servidor de áudio ausente).
                if let Ok(Some(_)) = proc.try_wait() {
                    write_failed = true;
                }
            }
        }
        if write_failed {
            if let Some(mut proc) = child.take() {
                let _ = proc.kill();
                let _ = proc.wait();
            }
            candidate = (candidate + 1) % 4;
            thread::sleep(Duration::from_millis(80));
        }
    }
}
