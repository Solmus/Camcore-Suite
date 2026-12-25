use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

/// Player PCM s16le 48 kHz mono leve, rodando fora da thread da UI.
/// Usa o primeiro backend disponível (PipeWire, PulseAudio, ALSA ou ffplay).
pub struct AudioPlayer {
    tx: SyncSender<Vec<u8>>,
    volume: Arc<AtomicU8>,
    muted: Arc<AtomicBool>,
}

impl AudioPlayer {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(64);
        let volume = Arc::new(AtomicU8::new(100));
        let muted = Arc::new(AtomicBool::new(false));
        let thread_volume = volume.clone();
        let thread_muted = muted.clone();
        thread::Builder::new()
            .name("camcore-audio".into())
            .spawn(move || audio_loop(rx, thread_volume, thread_muted))
            .ok();
        Self { tx, volume, muted }
    }

    pub fn enqueue_pcm(&self, pcm: Vec<u8>) {
        if pcm.is_empty() {
            return;
        }
        // Em caso de fila cheia, descarta o bloco mais antigo para manter baixa latência.
        if self.tx.try_send(pcm.clone()).is_err() {
            let _ = self.tx.try_send(pcm);
        }
    }

    pub fn set_volume(&self, value: u8) {
        self.volume.store(value.min(100), Ordering::Relaxed);
    }

    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }
}

fn spawn_player(index: usize) -> Option<Child> {
    let programs: [(&str, &[&str]); 4] = [
        (
            "pw-play",
            &[
                "--raw",
                "--rate=48000",
                "--channels=1",
                "--latency=50ms",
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
                "--client-name=camcore-client",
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
    Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

fn audio_loop(rx: Receiver<Vec<u8>>, volume: Arc<AtomicU8>, muted: Arc<AtomicBool>) {
    let mut candidate = 0usize;
    let mut child: Option<Child> = None;

    while let Ok(mut chunk) = rx.recv() {
        if child.is_none() {
            child = spawn_player(candidate);
            if child.is_none() {
                candidate = (candidate + 1) % 4;
                continue;
            }
        }

        let vol = volume.load(Ordering::Relaxed) as f32 / 100.0;
        let silent = muted.load(Ordering::Relaxed) || vol <= 0.0;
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

    if let Some(mut proc) = child.take() {
        if let Some(stdin) = proc.stdin.as_mut() {
            let _ = stdin.flush();
        }
        drop(proc.stdin.take());
        let _ = proc.try_wait();
    }
}
