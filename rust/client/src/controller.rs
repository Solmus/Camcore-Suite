use crate::audio::AudioPlayer;
use crate::bridge::{BridgeRequest, BridgeShared};
use crate::ffmpeg::{self, FfmpegEvent};
use crate::net::*;
use crate::update::{self, AssetKind, DownloadedUpdate, ReleaseInfo};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;
use tokio::process::Command as TokioCommand;
use tokio::sync::mpsc;
use tokio::time::{interval, timeout, MissedTickBehavior};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message as TMsg;

pub enum AppEvent {
    WsConnected { token: u64 },
    WsConnectFailed { token: u64, error: String },
    WsText { token: u64, text: String },
    WsBinary { token: u64, data: Vec<u8> },
    WsClosed { token: u64, reason: String },
    UdpPacket { data: Vec<u8>, from: SocketAddr },
    Adb(AdbSweepResult),
    Ffmpeg(FfmpegEvent),
    ReconnectTick { token: u64 },
    VcamProbe { ok: bool, available: bool, message: String, reply_id: Option<u64> },
    UpdateChecked { result: Result<ReleaseInfo, String>, manual: bool },
    UpdateDownloaded { result: Result<DownloadedUpdate, String> },
}

pub enum AdbSweepResult {
    Unavailable,
    Error,
    Ok { entries: Vec<AdbEntry>, unauthorized: bool },
}

#[derive(Clone)]
pub struct AdbEntry {
    pub serial: String,
    pub model: String,
    pub port: u16,
}

#[derive(Clone)]
struct Connecting {
    token: u64,
    target: Device,
    out_tx: mpsc::UnboundedSender<TMsg>,
}

struct Active {
    token: u64,
    target: Device,
    connected_at: u64,
    producer_status: Option<Value>,
    codec: Option<String>,
    stream_layout: Option<Value>,
    out_tx: mpsc::UnboundedSender<TMsg>,
}

#[derive(Clone)]
struct Status {
    state: String,
    text: String,
    detail: String,
    transport: Option<String>,
    device_name: Option<String>,
}

impl Status {
    fn json(&self) -> Value {
        json!({
            "state": self.state,
            "text": self.text,
            "detail": self.detail,
            "transport": self.transport,
            "deviceName": self.device_name,
        })
    }
}

#[derive(Clone)]
struct VirtualCam {
    available: bool,
    running: bool,
    device: String,
    message: String,
    input: Option<String>,
    width: u32,
    height: u32,
    target_width: u32,
    target_height: u32,
    synced: bool,
}

impl VirtualCam {
    fn json(&self) -> Value {
        json!({
            "available": self.available,
            "running": self.running,
            "device": self.device,
            "message": self.message,
            "input": self.input,
            "width": self.width,
            "height": self.height,
            "targetWidth": self.target_width,
            "targetHeight": self.target_height,
            "synced": self.synced,
        })
    }
}

struct FrameStats {
    video_frames: u64,
    bytes: u64,
    width: u32,
    height: u32,
    last_at: u64,
}

pub struct Controller {
    bridge: Arc<BridgeShared>,
    audio: AudioPlayer,
    audio_bytes: Arc<AtomicU64>,
    active_token: Arc<AtomicU64>,
    event_tx: mpsc::UnboundedSender<AppEvent>,
    ffmpeg_tx: mpsc::UnboundedSender<FfmpegEvent>,
    udp: Arc<UdpSocket>,
    settings_path: PathBuf,
    virtual_device: String,

    status: Status,
    devices: HashMap<String, Device>,
    active: Option<Active>,
    connecting: Option<Connecting>,
    next_conn_token: u64,
    next_reconnect_token: u64,
    reconnect_attempts: u32,
    locked_target: Option<Device>,
    auto_connect: bool,
    update_frequency: String,
    update_notify: bool,
    update_skipped_version: Option<String>,
    update_last_check: u64,
    update_checking: bool,
    update_downloading: bool,
    update_release: Option<ReleaseInfo>,
    update_phase: String,
    update_message: String,
    update_ready_path: Option<PathBuf>,
    update_ready_restart: bool,
    user_disconnected: bool,
    manual_selection: bool,
    quitting: bool,

    adb_available: Option<bool>,
    adb_busy: bool,
    adb_ports: HashMap<String, u16>,
    adb_launches: HashMap<String, u64>,

    vcam: VirtualCam,
    vcam_tx: Option<mpsc::Sender<Vec<u8>>>,
    vcam_kind: Option<String>,
    vcam_gen: u64,
    vcam_restart_at: u64,
    preview_tx: Option<mpsc::Sender<Vec<u8>>>,
    preview_gen: u64,
    preview_restart_at: u64,
    preview_synced: bool,
    last_video_size: Option<(u32, u32)>,
    pending_video: i32,

    frame_stats: FrameStats,
}

impl Controller {
    pub async fn new(
        bridge: Arc<BridgeShared>,
        event_tx: mpsc::UnboundedSender<AppEvent>,
        ffmpeg_tx: mpsc::UnboundedSender<FfmpegEvent>,
        audio: AudioPlayer,
    ) -> Self {
        let settings = load_settings();
        let locked_target = settings.last_target.as_ref().and_then(|t| {
            if t.ip.is_empty() {
                None
            } else {
                let port = t.port.unwrap_or(WS_PORT);
                Some(Device {
                    id: t
                        .id
                        .clone()
                        .unwrap_or_else(|| format!("manual:{}:{}", t.ip, port)),
                    name: t.name.clone().unwrap_or_else(|| format!("IP {}", t.ip)),
                    ip: t.ip.clone(),
                    port,
                    transport: t.transport.clone().unwrap_or_else(|| "wifi".into()),
                    serial: t.serial.clone(),
                    version: None,
                    last_seen: 0,
                })
            }
        });

        let udp = UdpSocket::bind("0.0.0.0:0")
            .await
            .expect("não foi possível abrir socket UDP de descoberta");
        let _ = udp.set_broadcast(true);
        let udp = Arc::new(udp);
        // Escuta ofertas de descoberta (porta UDP 8766) e repassa ao controlador.
        {
            let udp_rx = udp.clone();
            let ev_udp = event_tx.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                loop {
                    match udp_rx.recv_from(&mut buf).await {
                        Ok((n, from)) => {
                            let data = buf[..n].to_vec();
                            if ev_udp
                                .send(AppEvent::UdpPacket { data, from })
                                .is_err()
                            {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
            });
        }

        let virtual_device = std::env::var("CAMCORE_V4L2_DEVICE")
            .unwrap_or_else(|_| DEFAULT_VIRTUAL_DEVICE.to_string());

        let mut ctrl = Controller {
            bridge,
            audio,
            audio_bytes: Arc::new(AtomicU64::new(0)),
            active_token: Arc::new(AtomicU64::new(0)),
            event_tx: event_tx.clone(),
            ffmpeg_tx,
            udp,
            settings_path: settings_path(),
            virtual_device: virtual_device.clone(),
            status: Status {
                state: "idle".into(),
                text: "Pronto".into(),
                detail: "Aguardando descoberta automática".into(),
                transport: None,
                device_name: None,
            },
            devices: HashMap::new(),
            active: None,
            connecting: None,
            next_conn_token: 1,
            next_reconnect_token: 1,
            reconnect_attempts: 0,
            locked_target,
            auto_connect: settings.auto_connect,
            update_frequency: settings.update_frequency,
            update_notify: settings.update_notify,
            update_skipped_version: settings.update_skipped_version,
            update_last_check: settings.update_last_check,
            update_checking: false,
            update_downloading: false,
            update_release: None,
            update_phase: "idle".into(),
            update_message: "Ainda não verificado".into(),
            update_ready_path: None,
            update_ready_restart: false,
            user_disconnected: false,
            manual_selection: false,
            quitting: false,
            adb_available: None,
            adb_busy: false,
            adb_ports: HashMap::new(),
            adb_launches: HashMap::new(),
            vcam: VirtualCam {
                available: false,
                running: false,
                device: virtual_device,
                message: "Verificando câmera virtual...".into(),
                input: None,
                width: 0,
                height: 0,
                target_width: 0,
                target_height: 0,
                synced: false,
            },
            vcam_tx: None,
            vcam_kind: None,
            vcam_gen: 1,
            vcam_restart_at: 0,
            preview_tx: None,
            preview_gen: 1,
            preview_restart_at: 0,
            preview_synced: false,
            last_video_size: None,
            pending_video: 0,
            frame_stats: FrameStats {
                video_frames: 0,
                bytes: 0,
                width: 0,
                height: 0,
                last_at: now_ms(),
            },
        };
        ctrl.update_virtual_cam_availability(true).await;
        ctrl
    }

    pub async fn run(mut self, mut cmd_rx: mpsc::UnboundedReceiver<BridgeRequest>, mut ev_rx: mpsc::UnboundedReceiver<AppEvent>) {
        let mut discovery_tick = interval(Duration::from_millis(2000));
        let mut sweep_tick = interval(Duration::from_millis(5000));
        let mut adb_tick = interval(Duration::from_millis(3000));
        let mut stats_tick = interval(Duration::from_millis(1000));
        let mut update_tick = interval(Duration::from_secs(1800));
        for tick in [&mut discovery_tick, &mut sweep_tick, &mut adb_tick, &mut stats_tick, &mut update_tick] {
            tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        }

        // Descoberta imediata ao abrir, como no cliente Electron.
        self.send_discovery().await;
        self.trigger_adb_sweep();
        self.emit_devices().await;
        self.emit_status().await;
        self.emit_virtual_cam().await;

        loop {
            if self.quitting {
                break;
            }
            tokio::select! {
                Some(req) = cmd_rx.recv() => {
                    self.handle_bridge_request(req).await;
                }
                Some(ev) = ev_rx.recv() => {
                    self.handle_event(ev).await;
                }
                _ = discovery_tick.tick() => {
                    self.send_discovery().await;
                }
                _ = sweep_tick.tick() => {
                    self.sweep_devices().await;
                    self.update_virtual_cam_availability(false).await;
                }
                _ = adb_tick.tick() => {
                    self.trigger_adb_sweep();
                }
                _ = stats_tick.tick() => {
                    self.emit_stats().await;
                }
                _ = update_tick.tick() => {
                    self.maybe_check_update(false).await;
                }
            }
        }
    }

    fn event_tx(&self) -> mpsc::UnboundedSender<AppEvent> {
        self.event_tx.clone()
    }

    async fn emit_status(&self) {
        self.bridge.send_event("camcore:status", vec![self.status.json()]).await;
    }

    async fn set_status(&mut self, state: &str, text: impl Into<String>, detail: impl Into<String>, transport: Option<String>, device_name: Option<String>) {
        self.status = Status {
            state: state.into(),
            text: text.into(),
            detail: detail.into(),
            transport,
            device_name,
        };
        self.emit_status().await;
    }

    async fn emit_virtual_cam(&self) {
        self.bridge.send_event("camcore:virtualcam", vec![self.vcam.json()]).await;
    }

    fn devices_array(&self) -> Vec<Value> {
        let mut list: Vec<&Device> = self.devices.values().collect();
        list.sort_by_key(|d| match d.transport.as_str() {
            "usb" => 0,
            "wifi" => 1,
            "manual" => 2,
            _ => 9,
        });
        list.into_iter()
            .map(|d| {
                json!({
                    "id": d.id,
                    "name": d.name,
                    "ip": d.ip,
                    "port": d.port,
                    "transport": d.transport,
                    "serial": d.serial,
                    "lastSeen": d.last_seen,
                    "version": d.version,
                })
            })
            .collect()
    }

    async fn emit_devices(&self) {
        self.bridge.send_event("camcore:devices", vec![json!(self.devices_array())]).await;
    }

    fn active_json(&self) -> Value {
        match &self.active {
            Some(a) => json!({
                "name": a.target.name,
                "ip": a.target.ip,
                "port": a.target.port,
                "transport": a.target.transport,
                "connectedAt": a.connected_at,
                "producerStatus": a.producer_status,
            }),
            None => Value::Null,
        }
    }

    fn state_json(&self) -> Value {
        json!({
            "platform": "linux",
            "version": APP_VERSION,
            "wsPort": WS_PORT,
            "discoveryPort": DISCOVERY_PORT,
            "status": self.status.json(),
            "devices": self.devices_array(),
            "active": self.active_json(),
            "virtualCam": self.vcam.json(),
            "autoConnect": self.auto_connect,
            "localIps": local_addresses(),
            "adbAvailable": self.adb_available,
            "adbDevices": self.adb_ports.keys().cloned().collect::<Vec<_>>(),
        })
    }

    /* ----------------------------- Eventos ---------------------------- */

    async fn handle_event(&mut self, ev: AppEvent) {
        match ev {
            AppEvent::WsConnected { token } => self.on_ws_connected(token).await,
            AppEvent::WsConnectFailed { token, error } => self.on_ws_connect_failed(token, error).await,
            AppEvent::WsText { token, text } => {
                if self.active.as_ref().map(|a| a.token) == Some(token) {
                    self.handle_text(&text).await;
                }
            }
            AppEvent::WsBinary { token, data } => {
                if self.active.as_ref().map(|a| a.token) == Some(token) {
                    self.handle_binary(data).await;
                }
            }
            AppEvent::WsClosed { token, reason } => self.on_ws_closed(token, reason).await,
            AppEvent::UdpPacket { data, from } => self.handle_udp_packet(&data, from).await,
            AppEvent::Adb(result) => self.handle_adb_result(result).await,
            AppEvent::Ffmpeg(ev) => self.handle_ffmpeg_event(ev).await,
            AppEvent::ReconnectTick { token } => self.on_reconnect_tick(token).await,
            AppEvent::VcamProbe { ok, available, message, reply_id } => {
                self.vcam.available = available;
                if !self.vcam.running {
                    self.vcam.message = if available && ok {
                        "Câmera virtual pronta".into()
                    } else {
                        message
                    };
                }
                self.emit_virtual_cam().await;
                if let Some(id) = reply_id {
                    let mut result = self.vcam.json();
                    result["ok"] = json!(ok);
                    self.bridge.send_response(id, Ok(result)).await;
                }
            }
            AppEvent::UpdateChecked { result, manual } => {
                self.update_checking = false;
                match result {
                    Ok(release) => {
                        self.update_last_check = update::now_secs();
                        self.save_settings();
                        if update::is_newer(&release.version, APP_VERSION) {
                            let skipped = self
                                .update_skipped_version
                                .as_deref()
                                .map(|v| v == release.version)
                                .unwrap_or(false);
                            self.update_phase = "available".into();
                            self.update_message = format!("Versão {} disponível para instalação", release.tag);
                            let prompt = manual || (self.update_notify && !skipped);
                            self.update_release = Some(release);
                            self.emit_update(prompt, manual).await;
                        } else {
                            self.update_release = None;
                            self.update_phase = "up_to_date".into();
                            self.update_message = format!(
                                "Você está na versão mais recente ({})",
                                APP_VERSION
                            );
                            self.emit_update(false, manual).await;
                        }
                    }
                    Err(err) => {
                        self.update_phase = "error".into();
                        self.update_message = format!("Não foi possível verificar atualizações: {err}");
                        self.emit_update(false, manual).await;
                    }
                }
            }
            AppEvent::UpdateDownloaded { result } => {
                self.update_downloading = false;
                match result {
                    Ok(download) => {
                        self.update_release = None;
                        self.update_phase = "ready".into();
                        self.update_ready_path = Some(download.path.clone());
                        self.update_ready_restart = download.replaced_running;
                        match download.kind {
                            AssetKind::AppImage if download.replaced_running => {
                                self.update_message = format!(
                                    "Atualização {} instalada. Feche e abra o Camcore novamente.",
                                    download.version
                                );
                            }
                            AssetKind::AppImage => {
                                self.update_message = format!(
                                    "AppImage {} baixado em {}",
                                    download.version,
                                    download.path.display()
                                );
                                let parent = download.path.parent().map(|p| p.to_path_buf());
                                if let Some(parent) = parent {
                                    toggle_open_path(parent);
                                }
                            }
                            AssetKind::Deb | AssetKind::Rpm => {
                                self.update_message = format!(
                                    "Instalador {} baixado em {}. Abrindo o instalador do sistema...",
                                    download.version,
                                    download.path.display()
                                );
                                toggle_open_path(download.path.clone());
                            }
                            AssetKind::Sh => {
                                self.update_message = format!(
                                    "Instalador {} baixado em {}. Abra a pasta para executá-lo.",
                                    download.version,
                                    download.path.display()
                                );
                                let parent = download.path.parent().map(|p| p.to_path_buf());
                                if let Some(parent) = parent {
                                    toggle_open_path(parent);
                                }
                            }
                        }
                        self.emit_update(false, false).await;
                    }
                    Err(err) => {
                        self.update_phase = "error".into();
                        self.update_message = format!("Falha ao baixar atualização: {err}");
                        self.emit_update(false, false).await;
                    }
                }
            }
        }
    }

    /* ------------------------- Atualizações -------------------------- */

    fn update_json(&self, prompt: bool, manual: bool) -> Value {
        let available = self.update_release.as_ref();
        json!({
            "phase": self.update_phase,
            "message": self.update_message,
            "checking": self.update_checking,
            "downloading": self.update_downloading,
            "currentVersion": APP_VERSION,
            "availableVersion": available.map(|r| r.version.clone()),
            "availableTag": available.map(|r| r.tag.clone()),
            "notes": available.map(|r| r.notes.clone()).unwrap_or_default(),
            "htmlUrl": available.map(|r| r.html_url.clone()).unwrap_or_else(|| update::RELEASES_URL.to_string()),
            "frequency": self.update_frequency,
            "notify": self.update_notify,
            "lastCheck": self.update_last_check,
            "readyPath": self.update_ready_path.as_ref().map(|p| p.display().to_string()),
            "restartRequired": self.update_ready_restart,
            "prompt": prompt,
            "manual": manual,
        })
    }

    async fn emit_update(&self, prompt: bool, manual: bool) {
        self.bridge
            .send_event("camcore:update", vec![self.update_json(prompt, manual)])
            .await;
    }

    async fn maybe_check_update(&mut self, manual: bool) {
        if self.update_checking || self.update_downloading {
            return;
        }
        if !manual {
            let interval_secs: u64 = match self.update_frequency.as_str() {
                "daily" => 24 * 60 * 60,
                "weekly" => 7 * 24 * 60 * 60,
                "monthly" => 30 * 24 * 60 * 60,
                "never" => return,
                _ => 24 * 60 * 60,
            };
            if self.update_last_check > 0
                && update::now_secs().saturating_sub(self.update_last_check) < interval_secs
            {
                return;
            }
        }
        self.update_checking = true;
        self.update_phase = "checking".into();
        self.update_message = "Verificando atualizações...".into();
        self.emit_update(false, manual).await;
        let ev_tx = self.event_tx.clone();
        tokio::spawn(async move {
            let result = update::fetch_latest_release().await;
            let _ = ev_tx.send(AppEvent::UpdateChecked { result, manual });
        });
    }

    async fn start_update_download(&mut self) -> Result<(), String> {
        if self.update_downloading {
            return Ok(());
        }
        let Some(release) = self.update_release.clone() else {
            return Err("Nenhuma atualização disponível para baixar.".into());
        };
        let kind = update::detect_asset_kind();
        let Some(asset) = update::select_client_asset(&release, kind).cloned() else {
            return Err(format!(
                "Arquivo de atualização ({}) não encontrado na release {}.",
                kind.extension(),
                release.tag
            ));
        };
        self.update_downloading = true;
        self.update_phase = "downloading".into();
        self.update_message = format!("Baixando {}...", asset.name);
        self.emit_update(false, false).await;
        let ev_tx = self.event_tx.clone();
        let version = release.version.clone();
        let release_for_download = release.clone();
        tokio::spawn(async move {
            let result = async {
                let downloaded =
                    update::download_and_verify(&release_for_download, &asset, kind).await?;
                let (path, replaced_running) =
                    update::install_downloaded_asset(kind, &downloaded)?;
                Ok(DownloadedUpdate {
                    path,
                    kind,
                    replaced_running,
                    version,
                })
            }
            .await;
            let _ = ev_tx.send(AppEvent::UpdateDownloaded { result });
        });
        Ok(())
    }

    /* ------------------------- Descoberta UDP ------------------------- */

    async fn send_discovery(&self) {
        let payload = json!({
            "magic": "camcore",
            "type": "discover",
            "version": PROTOCOL_VERSION,
            "host": hostname(),
            "port": WS_PORT,
        })
        .to_string();
        let bytes = payload.as_bytes();
        let mut targets: HashSet<String> = broadcast_addresses().into_iter().collect();
        if let Some(locked) = &self.locked_target {
            if !locked.ip.is_empty() && !locked.ip.contains(':') {
                targets.insert(locked.ip.clone());
            }
        }
        for device in self.devices.values() {
            if device.transport == "wifi" && !device.ip.contains(':') {
                targets.insert(device.ip.clone());
            }
        }
        for ip in targets {
            let addr = format!("{ip}:{DISCOVERY_PORT}");
            let _ = self.udp.send_to(bytes, addr).await;
        }
    }

    async fn handle_udp_packet(&mut self, data: &[u8], from: SocketAddr) {
        let Ok(text) = std::str::from_utf8(data) else { return };
        let Ok(msg) = serde_json::from_str::<Value>(text) else { return };
        if msg.get("magic").and_then(|v| v.as_str()) != Some("camcore") {
            return;
        }
        if msg.get("type").and_then(|v| v.as_str()) != Some("offer") {
            return;
        }
        let ip = msg
            .get("ip")
            .and_then(|v| v.as_str())
            .map(normalize_ip)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| remote_addr_ip(&from));
        if ip.is_empty() {
            return;
        }
        let port = msg.get("port").and_then(|v| v.as_u64()).unwrap_or(WS_PORT as u64) as u16;
        let device_id = msg.get("deviceId").and_then(|v| v.as_str()).unwrap_or("");
        let id = if !device_id.is_empty() {
            format!("wifi:{device_id}")
        } else {
            format!("wifi:{ip}:{port}")
        };
        let name = msg
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from)
            .unwrap_or_else(|| format!("Android ({ip})"));
        let version = msg.get("version").and_then(|v| v.as_str()).map(String::from);
        let device = self.touch_device(Device {
            id,
            name,
            ip,
            port,
            transport: "wifi".into(),
            serial: None,
            version,
            last_seen: now_ms(),
        });
        self.emit_devices().await;

        if self.active.is_some() || self.user_disconnected || !self.auto_connect {
            return;
        }
        let manual_locked = self
            .locked_target
            .as_ref()
            .map(|t| t.transport == "manual")
            .unwrap_or(false);
        if manual_locked {
            let matches = self
                .locked_target
                .as_ref()
                .map(|t| same_target(t, &device))
                .unwrap_or(false);
            if self.connecting.is_none() && matches {
                let _ = self.connect_to_device(device, false).await;
            }
            return;
        }
        let allowed = !self.manual_selection
            || self
                .locked_target
                .as_ref()
                .map(|t| same_target(t, &device))
                .unwrap_or(false);
        if !allowed {
            return;
        }
        if self.has_usb_device() {
            return;
        }
        let stale_attempt = match &self.connecting {
            Some(conn) => !same_target(&conn.target, &device) && !self.devices.contains_key(&conn.target.id),
            None => false,
        };
        if self.connecting.is_none() || stale_attempt {
            let _ = self.connect_to_device(device, false).await;
        }
    }

    fn has_usb_device(&self) -> bool {
        let now = now_ms();
        self.devices
            .values()
            .any(|d| d.transport == "usb" && now.saturating_sub(d.last_seen) < 15000)
    }

    async fn sweep_devices(&mut self) {
        let now = now_ms();
        let mut changed = false;
        self.devices.retain(|_, d| {
            if d.transport == "wifi" && now.saturating_sub(d.last_seen) > 15000 {
                changed = true;
                false
            } else {
                true
            }
        });
        if changed {
            self.emit_devices().await;
        }
    }

    fn touch_device(&mut self, mut device: Device) -> Device {
        if let Some(old) = self.devices.get(&device.id) {
            if device.name.is_empty() {
                device.name = old.name.clone();
            }
            if device.version.is_none() {
                device.version = old.version.clone();
            }
            if device.serial.is_none() {
                device.serial = old.serial.clone();
            }
        }
        device.last_seen = now_ms();
        self.devices.insert(device.id.clone(), device.clone());
        device
    }

    /* ------------------------------ ADB ------------------------------- */

    fn trigger_adb_sweep(&mut self) {
        if self.adb_busy || self.quitting {
            return;
        }
        self.adb_busy = true;
        let ev_tx = self.event_tx.clone();
        let existing: Vec<(String, u16)> = self.adb_ports.iter().map(|(k, v)| (k.clone(), *v)).collect();
        tokio::spawn(async move {
            let mut cmd = TokioCommand::new("adb");
            cmd.args(["devices", "-l"]);
            cmd.kill_on_drop(true);
            let output = match timeout(Duration::from_millis(5000), cmd.output()).await {
                Ok(Ok(out)) => out,
                Ok(Err(err)) => {
                    if err.kind() == std::io::ErrorKind::NotFound {
                        let _ = ev_tx.send(AppEvent::Adb(AdbSweepResult::Unavailable));
                    } else {
                        let _ = ev_tx.send(AppEvent::Adb(AdbSweepResult::Error));
                    }
                    return;
                }
                Err(_) => {
                    let _ = ev_tx.send(AppEvent::Adb(AdbSweepResult::Error));
                    return;
                }
            };
            if !output.status.success() {
                let _ = ev_tx.send(AppEvent::Adb(AdbSweepResult::Error));
                return;
            }
            let stdout = String::from_utf8_lossy(&output.stdout).to_string();
            let mut ports: HashMap<String, u16> = existing.into_iter().collect();
            let mut entries = Vec::new();
            let mut unauthorized = false;
            for line in stdout.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with("List of devices") || line.starts_with('*') {
                    continue;
                }
                let mut parts = line.split_whitespace();
                let Some(serial) = parts.next() else { continue };
                let Some(state) = parts.next() else { continue };
                if state == "unauthorized" {
                    unauthorized = true;
                    continue;
                }
                if state != "device" {
                    continue;
                }
                let rest: Vec<&str> = parts.collect();
                let model = rest
                    .iter()
                    .find_map(|tok| tok.strip_prefix("model:"))
                    .unwrap_or(serial)
                    .replace('_', " ");
                let port = if let Some(p) = ports.get(serial) {
                    *p
                } else {
                    let mut candidate = 18765u16 + ports.len() as u16;
                    while ports.values().any(|v| *v == candidate) {
                        candidate += 1;
                    }
                    ports.insert(serial.to_string(), candidate);
                    candidate
                };
                let mut fwd = TokioCommand::new("adb");
                fwd.args(["-s", serial, "forward", &format!("tcp:{port}"), &format!("tcp:{WS_PORT}")]);
                fwd.kill_on_drop(true);
                let ok = matches!(timeout(Duration::from_millis(6000), fwd.status()).await, Ok(Ok(s)) if s.success());
                if !ok {
                    ports.remove(serial);
                    continue;
                }
                entries.push(AdbEntry {
                    serial: serial.to_string(),
                    model,
                    port,
                });
            }
            let _ = ev_tx.send(AppEvent::Adb(AdbSweepResult::Ok { entries, unauthorized }));
        });
    }

    async fn handle_adb_result(&mut self, result: AdbSweepResult) {
        self.adb_busy = false;
        match result {
            AdbSweepResult::Unavailable => {
                self.adb_available = Some(false);
            }
            AdbSweepResult::Error => {
                self.adb_available = Some(true);
            }
            AdbSweepResult::Ok { entries, unauthorized } => {
                self.adb_available = Some(true);
                if unauthorized && self.active.is_none() && self.connecting.is_none() {
                    let tr = self.status.transport.clone();
                    let dn = self.status.device_name.clone();
                    self.set_status(
                        "error",
                        "USB: autorize a depuração no celular",
                        "Aceite o aviso \"Permitir depuração USB\" na tela do Android.",
                        tr,
                        dn,
                    )
                    .await;
                }

                let old_ports = self.adb_ports.clone();
                let mut new_ports = HashMap::new();
                for entry in &entries {
                    new_ports.insert(entry.serial.clone(), entry.port);
                }
                self.adb_ports = new_ports;
                for (serial, port) in &old_ports {
                    if !self.adb_ports.contains_key(serial) {
                        self.spawn_remove_forward(serial.clone(), *port);
                    }
                }

                let mut seen_serials: HashSet<String> = HashSet::new();
                for entry in entries {
                    seen_serials.insert(entry.serial.clone());
                    let device = self.touch_device(Device {
                        id: format!("usb:{}", entry.serial),
                        name: format!("{} (USB)", entry.model),
                        ip: "127.0.0.1".into(),
                        port: entry.port,
                        transport: "usb".into(),
                        serial: Some(entry.serial.clone()),
                        version: None,
                        last_seen: now_ms(),
                    });

                    if self.auto_connect && !self.user_disconnected {
                        let manual_locked = self
                            .locked_target
                            .as_ref()
                            .map(|t| t.transport == "manual")
                            .unwrap_or(false);
                        if !manual_locked && !self.manual_selection {
                            self.launch_android_app(&entry.serial);
                            let usb_already_active = self
                                .active
                                .as_ref()
                                .map(|a| a.target.transport == "usb" && a.target.serial.as_deref() == Some(entry.serial.as_str()))
                                .unwrap_or(false);
                            let usb_connecting = self
                                .connecting
                                .as_ref()
                                .map(|c| c.target.transport == "usb" && c.target.serial.as_deref() == Some(entry.serial.as_str()))
                                .unwrap_or(false);
                            if !usb_already_active && !usb_connecting {
                                let active_not_usb = self
                                    .active
                                    .as_ref()
                                    .map(|a| a.target.transport != "usb")
                                    .unwrap_or(true);
                                if active_not_usb {
                                    let _ = self.connect_to_device(device, false).await;
                                }
                            }
                        }
                    }
                }

                let stale_ids: Vec<String> = self
                    .devices
                    .values()
                    .filter(|d| d.transport == "usb" && !d.serial.as_ref().map(|s| seen_serials.contains(s)).unwrap_or(false))
                    .map(|d| d.id.clone())
                    .collect();
                for id in stale_ids {
                    if let Some(removed) = self.devices.remove(&id) {
                        let active_matches = self
                            .active
                            .as_ref()
                            .map(|a| a.target.serial.is_some() && a.target.serial == removed.serial)
                            .unwrap_or(false);
                        if active_matches {
                            self.close_socket(Some("Dispositivo USB desconectado"), false).await;
                        }
                        let _ = old_ports.get(removed.serial.as_deref().unwrap_or(""));
                    }
                }
                self.emit_devices().await;
            }
        }
    }

    fn launch_android_app(&mut self, serial: &str) {
        if serial.is_empty() {
            return;
        }
        let now = now_ms();
        if let Some(last) = self.adb_launches.get(serial) {
            if now.saturating_sub(*last) < 20000 {
                return;
            }
        }
        self.adb_launches.insert(serial.to_string(), now);
        let serial_owned = serial.to_string();
        tokio::spawn(async move {
            let mut cmd = TokioCommand::new("adb");
            cmd.args([
                "-s",
                &serial_owned,
                "shell",
                "am",
                "start",
                "-n",
                "com.camcore.suite/.MainActivity",
            ]);
            cmd.stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            cmd.kill_on_drop(true);
            let _ = timeout(Duration::from_millis(8000), cmd.status()).await;
        });
    }

    fn spawn_remove_forward(&self, serial: String, port: u16) {
        tokio::spawn(async move {
            let mut cmd = TokioCommand::new("adb");
            cmd.args(["-s", &serial, "forward", "--remove", &format!("tcp:{port}")]);
            cmd.kill_on_drop(true);
            let _ = timeout(Duration::from_millis(3000), cmd.status()).await;
        });
    }

    fn remove_all_forwards(&mut self) {
        let ports: Vec<(String, u16)> = self.adb_ports.drain().collect();
        for (serial, port) in ports {
            self.spawn_remove_forward(serial, port);
        }
    }

    /* ------------------------- WebSocket servidor --------------------- */

    fn start_ws(&mut self, device: Device) {
        let token = self.next_conn_token;
        self.next_conn_token += 1;
        let (out_tx, out_rx) = mpsc::unbounded_channel::<TMsg>();
        self.connecting = Some(Connecting {
            token,
            target: device.clone(),
            out_tx,
        });
        let url = target_url(&device);
        let ev_tx = self.event_tx.clone();
        let audio = self.audio.clone();
        let audio_bytes = self.audio_bytes.clone();
        let active_token = self.active_token.clone();
        tokio::spawn(async move {
            ws_task(
                token,
                url,
                out_rx,
                ev_tx,
                audio,
                audio_bytes,
                active_token,
            )
            .await;
        });
    }

    async fn on_ws_connected(&mut self, token: u64) {
        let Some(connecting) = self.connecting.take() else { return };
        if connecting.token != token {
            // Conexão antiga; devolve para o estado anterior se ainda for a atual.
            if self.connecting.is_none() {
                self.connecting = Some(connecting);
            }
            return;
        }
        let target = connecting.target.clone();
        let out_tx = connecting.out_tx;
        self.reconnect_attempts = 0;
        self.locked_target = Some(target.clone());
        self.last_video_size = None;
        self.active_token.store(token, Ordering::Release);
        let connected_at = now_ms();
        self.active = Some(Active {
            token,
            target: target.clone(),
            connected_at,
            producer_status: None,
            codec: None,
            stream_layout: None,
            out_tx: out_tx.clone(),
        });
        let tr = target.transport.to_uppercase();
        self.set_status(
            "connected",
            format!("Conectado a {}", if target.name.is_empty() { target.ip.clone() } else { target.name.clone() }),
            format!("via {tr}"),
            Some(target.transport.clone()),
            Some(target.name.clone()),
        )
        .await;
        let hello = json!({
            "type": "consumer_hello",
            "role": "consumer",
            "app": APP_NAME,
            "version": APP_VERSION,
            "protocol": PROTOCOL_VERSION,
            "hostname": hostname(),
            "os": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        });
        let _ = out_tx.send(TMsg::Text(hello.to_string().into()));
        self.save_settings();
        self.emit_devices().await;
        self.bridge.send_event("camcore:active", vec![self.active_json()]).await;
    }

    async fn on_ws_connect_failed(&mut self, token: u64, error: String) {
        if self.connecting.as_ref().map(|c| c.token) != Some(token) {
            return;
        }
        let device = self.connecting.take().map(|c| c.target).unwrap_or_else(|| Device {
            id: "unknown".into(),
            name: String::new(),
            ip: String::new(),
            port: WS_PORT,
            transport: "wifi".into(),
            serial: None,
            version: None,
            last_seen: 0,
        });
        let quiet = self.auto_connect
            && !self.user_disconnected
            && !self.manual_selection
            && self.reconnect_attempts < 2;
        if quiet {
            let name = if device.name.is_empty() {
                device.ip.clone()
            } else {
                device.name.clone()
            };
            self.set_status(
                "connecting",
                format!("Conectando a {name}..."),
                "Aguardando o servidor Android...",
                Some(device.transport.clone()),
                Some(device.name.clone()),
            )
            .await;
        } else {
            self.set_status(
                "error",
                "Não foi possível conectar",
                error,
                Some(device.transport.clone()),
                Some(device.name.clone()),
            )
            .await;
        }
        if device.transport == "usb" {
            if let Some(serial) = &device.serial {
                self.launch_android_app(serial);
            }
        }
        self.schedule_reconnect(device);
    }

    async fn on_ws_closed(&mut self, token: u64, _reason: String) {
        let was_connecting = self.connecting.as_ref().map(|c| c.token) == Some(token);
        let was_active = self.active.as_ref().map(|a| a.token) == Some(token);
        if was_connecting {
            let device = self.connecting.take().map(|c| c.target).unwrap_or_else(|| Device {
                id: "unknown".into(),
                name: String::new(),
                ip: String::new(),
                port: WS_PORT,
                transport: "wifi".into(),
                serial: None,
                version: None,
                last_seen: 0,
            });
            let quiet = self.auto_connect
                && !self.user_disconnected
                && !self.manual_selection
                && self.reconnect_attempts < 2;
            if quiet {
                let name = if device.name.is_empty() {
                    device.ip.clone()
                } else {
                    device.name.clone()
                };
                self.set_status(
                    "connecting",
                    format!("Conectando a {name}..."),
                    "Aguardando o servidor Android...",
                    Some(device.transport.clone()),
                    Some(device.name.clone()),
                )
                .await;
            } else {
                self.set_status(
                    "error",
                    "Não foi possível conectar",
                    "Falha de conexão",
                    Some(device.transport.clone()),
                    Some(device.name.clone()),
                )
                .await;
            }
            if device.transport == "usb" {
                if let Some(serial) = &device.serial {
                    self.launch_android_app(serial);
                }
            }
            self.schedule_reconnect(device);
        } else if was_active {
            self.active_token.store(0, Ordering::Release);
            let target = self.active.take().map(|a| a.target).unwrap_or_else(|| Device {
                id: "unknown".into(),
                name: String::new(),
                ip: String::new(),
                port: WS_PORT,
                transport: "wifi".into(),
                serial: None,
                version: None,
                last_seen: 0,
            });
            self.stop_virtual_cam().await;
            self.stop_preview();
            self.set_status(
                "idle",
                "Conexão encerrada",
                "Tentando reconectar...",
                Some(target.transport.clone()),
                Some(target.name.clone()),
            )
            .await;
            self.emit_devices().await;
            self.schedule_reconnect(target);
        }
    }

    fn schedule_reconnect(&mut self, device: Device) {
        if self.quitting || !self.auto_connect || self.user_disconnected {
            return;
        }
        let target = self.locked_target.clone().unwrap_or(device);
        if target.ip.is_empty() {
            return;
        }
        self.next_reconnect_token += 1;
        let token = self.next_reconnect_token;
        self.reconnect_attempts = (self.reconnect_attempts + 1).min(10);
        // No arranque a câmera do celular pode levar alguns instantes para abrir
        // o WebSocket; tenta logo nas primeiras vezes e depois desacelera.
        let delay = match self.reconnect_attempts {
            1 => 500,
            2 => 1000,
            3 => 1500,
            _ => (1500 + self.reconnect_attempts * 500).min(5000),
        } as u64;
        let ev_tx = self.event_tx.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            let _ = ev_tx.send(AppEvent::ReconnectTick { token });
        });
    }

    async fn on_reconnect_tick(&mut self, token: u64) {
        if token != self.next_reconnect_token {
            return;
        }
        if self.active.is_some() || self.connecting.is_some() || self.quitting || !self.auto_connect || self.user_disconnected {
            return;
        }
        self.maybe_auto_connect().await;
        if self.active.is_some() || self.connecting.is_some() {
            return;
        }
        if let Some(target) = self.locked_target.clone() {
            if target.transport != "manual" && self.devices.is_empty() && !target.ip.is_empty() {
                if target.transport == "usb" {
                    if let Some(serial) = &target.serial {
                        self.launch_android_app(serial);
                    }
                    let _ = self.connect_to_device(target, false).await;
                } else {
                    let _ = self.connect_to_device(target, false).await;
                }
            }
        }
    }

    async fn maybe_auto_connect(&mut self) {
        if !self.auto_connect || self.user_disconnected || self.active.is_some() || self.connecting.is_some() {
            return;
        }
        let mut list: Vec<Device> = self.devices.values().cloned().collect();
        if let Some(usb) = list.iter().find(|d| d.transport == "usb").cloned() {
            let _ = self.connect_to_device(usb, false).await;
            return;
        }
        if let Some(locked) = self.locked_target.clone() {
            if locked.transport == "manual" && !locked.ip.is_empty() {
                let _ = self.connect_to_device(locked, false).await;
                return;
            }
            if let Some(preferred) = list
                .iter()
                .find(|d| d.transport == "wifi" && same_target(&locked, d))
                .cloned()
            {
                let _ = self.connect_to_device(preferred, false).await;
                return;
            }
        }
        list.retain(|d| d.transport == "wifi");
        list.sort_by(|a, b| b.last_seen.cmp(&a.last_seen));
        if let Some(wifi) = list.into_iter().next() {
            let _ = self.connect_to_device(wifi, false).await;
        }
    }

    async fn connect_to_device(&mut self, device: Device, manual: bool) -> Result<Value, String> {
        if device.ip.is_empty() {
            return Err("Endereço inválido".into());
        }
        if let Some(conn) = &self.connecting {
            if conn.target.key() == device.key() {
                return Ok(json!({"ok": true, "pending": true}));
            }
        }
        if let Some(active) = &mut self.active {
            if active.target.key() == device.key() {
                if manual {
                    self.locked_target = Some(device.clone());
                    self.user_disconnected = false;
                    active.target.transport = device.transport.clone();
                    if !device.name.is_empty() {
                        active.target.name = device.name.clone();
                    }
                    let name = if active.target.name.is_empty() { active.target.ip.clone() } else { active.target.name.clone() };
                    let tr = active.target.transport.clone();
                    let tr_upper = tr.to_uppercase();
                    self.save_settings();
                    self.set_status(
                        "connected",
                        format!("Conectado a {name}"),
                        format!("via {tr_upper}"),
                        Some(tr),
                        Some(name),
                    )
                    .await;
                }
                return Ok(json!({"ok": true, "already": true}));
            }
        }

        self.next_reconnect_token += 1;
        self.close_socket(None, true).await;

        if manual {
            self.locked_target = Some(device.clone());
            self.user_disconnected = false;
        }

        let name = if device.name.is_empty() { device.ip.clone() } else { device.name.clone() };
        let url = target_url(&device);
        self.set_status(
            "connecting",
            format!("Conectando a {name}..."),
            url,
            Some(device.transport.clone()),
            Some(device.name.clone()),
        )
        .await;
        self.start_ws(device);
        Ok(json!({"ok": true, "pending": true}))
    }

    async fn close_socket(&mut self, reason: Option<&str>, silent: bool) {
        self.next_reconnect_token += 1;
        self.connecting = None;
        self.active = None;
        self.active_token.store(0, Ordering::Release);
        self.stop_virtual_cam().await;
        self.stop_preview();
        if !silent {
            self.set_status(
                "idle",
                reason.unwrap_or("Desconectado"),
                "Aguardando conexão",
                None,
                None,
            )
            .await;
            self.emit_devices().await;
        }
    }

    fn send_json_ws(&self, obj: Value) -> bool {
        if let Some(active) = &self.active {
            return active.out_tx.send(TMsg::Text(obj.to_string().into())).is_ok();
        }
        false
    }

    fn send_control(&self, payload: &Value) {
        let mut map = serde_json::Map::new();
        map.insert("type".into(), Value::String("control".into()));
        if let Some(obj) = payload.as_object() {
            for (k, v) in obj {
                map.insert(k.clone(), v.clone());
            }
        }
        self.send_json_ws(Value::Object(map));
    }

    async fn handle_text(&mut self, text: &str) {
        let Ok(msg) = serde_json::from_str::<Value>(text) else { return };
        if !msg.is_object() {
            return;
        }
        let msg_type = msg.get("type").and_then(|v| v.as_str()).unwrap_or("");
        match msg_type {
            "shutdown_session" => {
                self.bridge.send_event("camcore:remote-shutdown", vec![]).await;
                self.quitting = true;
                self.cleanup().await;
                self.bridge.quit();
            }
            "server_hello" => {
                let mut device_name_for_status: Option<String> = None;
                if let Some(active) = &mut self.active {
                    if let Some(name) = msg
                        .get("deviceName")
                        .and_then(|v| v.as_str())
                        .or_else(|| msg.get("name").and_then(|v| v.as_str()))
                    {
                        if !name.is_empty() {
                            active.target.name = name.to_string();
                        }
                    }
                    device_name_for_status = Some(active.target.name.clone());
                    let producer_connected = msg.get("producerConnected").and_then(|v| v.as_bool()).unwrap_or(true);
                    if !producer_connected {
                        let name = active.target.name.clone();
                        let tr = active.target.transport.clone();
                        let text = format!("Conectado a {}", if name.is_empty() { "Android".into() } else { name.clone() });
                        self.set_status(
                            "connected",
                            text,
                            "Aguardando a câmera do celular...",
                            Some(tr),
                            Some(name),
                        )
                        .await;
                    }
                }
                let _ = device_name_for_status;
                self.emit_devices().await;
            }
            "producer_hello" | "status" | "producer_status" => {
                let label = msg
                    .get("deviceName")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .or_else(|| self.active.as_ref().map(|a| a.target.name.clone()))
                    .unwrap_or_else(|| "Android".into());
                let camera_ready = msg.get("cameraReady").and_then(|v| v.as_bool()).unwrap_or(true);
                let codec = msg.get("codec").and_then(|v| v.as_str()).map(String::from);
                let width = msg.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let height = msg.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let rotation = msg.get("rotation").and_then(|v| v.as_i64()).unwrap_or(0) as i32;

                if let Some(active) = &mut self.active {
                    active.producer_status = Some(msg.clone());
                    if let Some(c) = codec {
                        active.codec = Some(c);
                    }
                    if msg_type == "producer_hello" {
                        active.target.name = label.clone();
                    }
                    if width > 0 && height > 0 {
                        let ratio = width as f64 / height as f64;
                        let previous = active.stream_layout.clone();
                        let prev_w = previous.as_ref().and_then(|v| v.get("width")).and_then(|v| v.as_u64()).unwrap_or(0);
                        let prev_h = previous.as_ref().and_then(|v| v.get("height")).and_then(|v| v.as_u64()).unwrap_or(0);
                        let prev_rot = previous.as_ref().and_then(|v| v.get("rotation")).and_then(|v| v.as_i64()).unwrap_or(0);
                        let size_changed = previous.is_none() || prev_w != width as u64 || prev_h != height as u64;
                        let orientation_changed = size_changed || prev_rot != rotation as i64;
                        self.last_video_size = Some((width, height));
                        self.frame_stats.width = width;
                        self.frame_stats.height = height;
                        let orientation = if ratio >= 1.0 { "landscape" } else { "portrait" };
                        let layout = json!({
                            "width": width,
                            "height": height,
                            "rotation": rotation,
                            "orientation": orientation,
                        });
                        if let Some(active) = &mut self.active {
                            active.stream_layout = Some(layout.clone());
                        }
                        let _ = size_changed;
                        if orientation_changed {
                            self.bridge.send_event("camcore:stream-orientation", vec![layout]).await;
                        }
                    }
                }

                if msg_type == "producer_hello" {
                    self.emit_devices().await;
                }

                let tr = self
                    .active
                    .as_ref()
                    .map(|a| a.target.transport.clone())
                    .unwrap_or_default();
                if camera_ready {
                    let res = msg
                        .get("requestedResolution")
                        .and_then(|v| v.as_str())
                        .or_else(|| msg.get("resolution").and_then(|v| v.as_str()))
                        .map(|r| format!(" • {}", r.to_uppercase()))
                        .unwrap_or_default();
                    let fps = msg
                        .get("requestedFps")
                        .and_then(|v| v.as_u64())
                        .or_else(|| msg.get("fps").and_then(|v| v.as_u64()))
                        .map(|f| format!(" • {f} fps"))
                        .unwrap_or_default();
                    self.set_status(
                        "connected",
                        format!("Transmitindo de {label}{res}{fps}"),
                        format!("via {}", tr.to_uppercase()),
                        Some(tr.clone()),
                        Some(label.clone()),
                    )
                    .await;
                } else {
                    let detail = msg
                        .get("cameraError")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .unwrap_or("Aguardando permissão da câmera...")
                        .to_string();
                    self.set_status(
                        "connected",
                        format!("Conectado a {label}"),
                        detail,
                        Some(tr),
                        Some(label),
                    )
                    .await;
                }
                self.bridge.send_event("camcore:producer-status", vec![msg]).await;
            }
            "pong" => {}
            "error" => {
                let message = msg
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Erro desconhecido")
                    .to_string();
                let tr = self.status.transport.clone();
                let dn = self.status.device_name.clone();
                self.set_status("error", "Erro no servidor Android", message, tr, dn).await;
            }
            _ => {}
        }
    }

    /* ------------------------------ Mídia ----------------------------- */

    async fn handle_binary(&mut self, data: Vec<u8>) {
        if data.len() < 2 {
            return;
        }
        let media_type = data[0];
        let payload = data[1..].to_vec();
        match media_type {
            MEDIA_VIDEO => {
                self.frame_stats.video_frames += 1;
                self.frame_stats.bytes += payload.len() as u64;
                if let Some((w, h)) = ffmpeg::jpeg_size(&payload) {
                    if w > 0 && h > 0 {
                        self.frame_stats.width = w;
                        self.frame_stats.height = h;
                        self.last_video_size = Some((w, h));
                    }
                }
                self.feed_virtual_cam(payload.clone(), "mjpeg").await;
                if self.pending_video < 4 {
                    self.pending_video += 1;
                    self.bridge.send_media(MEDIA_VIDEO, payload).await;
                }
            }
            MEDIA_H264 => {
                self.frame_stats.video_frames += 1;
                self.frame_stats.bytes += payload.len() as u64;
                if let Some(active) = &mut self.active {
                    active.codec = Some("h264".into());
                }
                let is_key = ffmpeg::h264_has_idr(&payload);
                if is_key {
                    self.vcam.synced = true;
                    self.preview_synced = true;
                }
                if self.vcam.synced {
                    self.feed_virtual_cam(payload.clone(), "h264").await;
                }
                if self.preview_synced {
                    self.feed_preview_h264(payload);
                }
            }
            MEDIA_AUDIO => {
                // Fallback: o caminho normal já entrega o áudio direto do
                // ws_task ao player, sem disputar a fila de vídeo do controlador.
                self.audio_bytes
                    .fetch_add(payload.len() as u64, Ordering::Relaxed);
                self.audio.enqueue_pcm(payload);
            }
            _ => {}
        }
    }

    async fn update_virtual_cam_availability(&mut self, force: bool) {
        let exists = Path::new(&self.virtual_device).exists();
        if force || (exists != self.vcam.available && self.vcam_tx.is_none()) {
            self.vcam.available = exists;
            if self.vcam_tx.is_none() {
                self.vcam.message = if exists {
                    "Câmera virtual pronta".into()
                } else {
                    "v4l2loopback não carregado (execute o instalador .deb/.sh ou modprobe)".into()
                };
            }
            self.emit_virtual_cam().await;
        }
    }

    async fn ensure_virtual_cam(&mut self, kind: &str) {
        self.update_virtual_cam_availability(false).await;
        if !self.vcam.available {
            return;
        }
        if self.vcam_tx.is_some() {
            if self.vcam_kind.as_deref() != Some(kind) {
                self.stop_virtual_cam().await;
            } else {
                return;
            }
        }
        if now_ms() < self.vcam_restart_at {
            return;
        }
        let (target_w, target_h) = ffmpeg::choose_fixed_virtual_cam_size(
            &self.virtual_device,
            self.last_video_size,
            None,
        );
        self.vcam.target_width = target_w;
        self.vcam.target_height = target_h;
        self.vcam.width = target_w;
        self.vcam.height = target_h;
        self.vcam.input = Some(kind.to_string());
        let gen = self.vcam_gen;
        match ffmpeg::spawn_virtual_cam(
            self.virtual_device.clone(),
            target_w,
            target_h,
            kind.to_string(),
            gen,
            self.ffmpeg_tx.clone(),
        ) {
            Ok(tx) => {
                self.vcam_tx = Some(tx);
                self.vcam_kind = Some(kind.to_string());
                self.vcam.running = true;
                self.vcam.message = if kind == "h264" {
                    format!("H264 -> câmera virtual {target_w}x{target_h}")
                } else {
                    format!("MJPEG -> câmera virtual {target_w}x{target_h}")
                };
                self.emit_virtual_cam().await;
            }
            Err(message) => {
                self.vcam.running = false;
                self.vcam.message = message;
                self.emit_virtual_cam().await;
            }
        }
    }

    async fn feed_virtual_cam(&mut self, frame: Vec<u8>, kind: &str) {
        if !self.vcam.available {
            return;
        }
        if self.vcam_tx.is_none() {
            self.ensure_virtual_cam(kind).await;
        }
        let mut restart = false;
        if let Some(tx) = &self.vcam_tx {
            if tx.try_send(frame).is_err() {
                restart = true;
            }
        }
        if restart {
            // Quadro H.264 não pode ser descartado no meio do GOP: reinicia e
            // re-sincroniza no próximo IDR.
            self.vcam.synced = false;
            self.stop_virtual_cam().await;
        }
    }

    async fn stop_virtual_cam(&mut self) {
        self.vcam_gen += 1;
        if let Some(tx) = self.vcam_tx.take() {
            drop(tx);
        }
        self.vcam_kind = None;
        self.vcam.running = false;
        self.vcam.synced = false;
        self.vcam.target_width = 0;
        self.vcam.target_height = 0;
        self.vcam.input = None;
        self.emit_virtual_cam().await;
    }

    fn ensure_preview(&mut self) {
        if self.preview_tx.is_some() {
            return;
        }
        if now_ms() < self.preview_restart_at {
            return;
        }
        let gen = self.preview_gen;
        match ffmpeg::spawn_preview(gen, self.ffmpeg_tx.clone()) {
            Ok(tx) => {
                self.preview_tx = Some(tx);
            }
            Err(_) => {
                self.preview_restart_at = now_ms() + 3000;
            }
        }
    }

    fn feed_preview_h264(&mut self, frame: Vec<u8>) {
        self.ensure_preview();
        let mut restart = false;
        if let Some(tx) = &self.preview_tx {
            if tx.try_send(frame).is_err() {
                restart = true;
            }
        }
        if restart {
            self.preview_synced = false;
            self.stop_preview();
        }
    }

    fn stop_preview(&mut self) {
        self.preview_gen += 1;
        self.preview_tx = None;
        self.preview_synced = false;
    }

    async fn handle_ffmpeg_event(&mut self, ev: FfmpegEvent) {
        match ev {
            FfmpegEvent::PreviewJpeg { gen, data } => {
                if gen == self.preview_gen && self.preview_tx.is_some() && self.pending_video < 2 {
                    self.pending_video += 1;
                    self.bridge.send_media(MEDIA_VIDEO, data).await;
                }
            }
            FfmpegEvent::PreviewExit { gen } => {
                if gen == self.preview_gen {
                    self.preview_tx = None;
                    self.preview_synced = false;
                    self.preview_restart_at = now_ms() + 1000;
                }
            }
            FfmpegEvent::VirtualCamExit { gen, message } => {
                if gen == self.vcam_gen {
                    self.vcam_tx = None;
                    self.vcam_kind = None;
                    self.vcam.running = false;
                    self.vcam.synced = false;
                    self.vcam.target_width = 0;
                    self.vcam.target_height = 0;
                    self.vcam_restart_at = now_ms() + 1500;
                    self.vcam.message = if message.is_empty() {
                        "ffmpeg parou; reiniciando...".into()
                    } else {
                        message
                    };
                    self.emit_virtual_cam().await;
                }
            }
        }
    }

    async fn emit_stats(&mut self) {
        let now = now_ms();
        let elapsed = ((now.saturating_sub(self.frame_stats.last_at)) as f64 / 1000.0).max(0.001);
        let fps = (((self.frame_stats.video_frames as f64) / elapsed) * 10.0).round() / 10.0;
        let audio_bytes = self.audio_bytes.swap(0, Ordering::Relaxed);
        let total_bytes = self.frame_stats.bytes + audio_bytes;
        let kbps = ((total_bytes as f64 * 8.0) / elapsed / 1000.0).round();
        let audio_kbps = ((audio_bytes as f64 * 8.0) / elapsed / 1000.0).round();
        let stats = json!({
            "fps": fps,
            "kbps": kbps,
            "audioKbps": audio_kbps,
            "width": self.frame_stats.width,
            "height": self.frame_stats.height,
            "videoEnabled": self.active.is_some(),
        });
        self.bridge.send_event("camcore:stats", vec![stats]).await;
        self.frame_stats.video_frames = 0;
        self.frame_stats.bytes = 0;
        self.frame_stats.last_at = now;
    }

    /* -------------------- Câmera virtual (modprobe) -------------------- */

    async fn start_enable_virtual_cam(&mut self, reply_id: Option<u64>) {
        let device = self.virtual_device.clone();
        let ev_tx = self.event_tx.clone();
        tokio::spawn(async move {
            if Path::new(&device).exists() {
                tokio::time::sleep(Duration::from_millis(300)).await;
                let available = Path::new(&device).exists();
                let _ = ev_tx.send(AppEvent::VcamProbe {
                    ok: available,
                    available,
                    message: String::new(),
                    reply_id,
                });
                return;
            }
            let attempts: Vec<(&str, Vec<&str>)> = vec![
                (
                    "pkexec",
                    vec!["modprobe", "v4l2loopback", "video_nr=10", "card_label=Camcore Virtual Cam", "exclusive_caps=1"],
                ),
                (
                    "sudo",
                    vec!["-n", "modprobe", "v4l2loopback", "video_nr=10", "card_label=Camcore Virtual Cam", "exclusive_caps=1"],
                ),
            ];
            let mut last_error = String::new();
            for (cmd, args) in attempts {
                let mut command = TokioCommand::new(cmd);
                command.args(&args);
                command.kill_on_drop(true);
                match timeout(Duration::from_millis(20000), command.status()).await {
                    Ok(Ok(status)) if status.success() => {
                        tokio::time::sleep(Duration::from_millis(800)).await;
                        let available = Path::new(&device).exists();
                        if available {
                            let _ = ev_tx.send(AppEvent::VcamProbe {
                                ok: true,
                                available: true,
                                message: String::new(),
                                reply_id,
                            });
                            return;
                        }
                    }
                    Ok(Ok(status)) => {
                        last_error = format!("{cmd} retornou {}", status);
                    }
                    Ok(Err(err)) => {
                        last_error = err.to_string();
                    }
                    Err(_) => {
                        last_error = format!("{cmd} excedeu o tempo limite");
                    }
                }
            }
            let available = Path::new(&device).exists();
            let message = format!(
                "Não foi possível carregar o v4l2loopback. Use o instalador .deb/.sh. ({last_error})"
            );
            let _ = ev_tx.send(AppEvent::VcamProbe {
                ok: available,
                available,
                message,
                reply_id,
            });
        });
    }

    /* ----------------------- Persistência / janela -------------------- */

    fn load_settings_from_disk(&self) -> Settings {
        let path = self.settings_path.clone();
        let parse = |p: &Path| -> Option<Settings> {
            let raw = std::fs::read_to_string(p).ok()?;
            serde_json::from_str::<Settings>(&raw).ok()
        };
        if let Some(s) = parse(&path) {
            return s;
        }
        for legacy in legacy_settings_paths() {
            if let Some(s) = parse(&legacy) {
                return s;
            }
        }
        Settings::default()
    }

    fn save_settings(&self) {
        let last_target = self
            .active
            .as_ref()
            .map(|a| SavedTarget {
                id: Some(a.target.id.clone()),
                ip: a.target.ip.clone(),
                port: Some(a.target.port),
                name: Some(a.target.name.clone()),
                transport: Some(a.target.transport.clone()),
                serial: a.target.serial.clone(),
            })
            .or_else(|| {
                self.locked_target.as_ref().map(|t| SavedTarget {
                    id: Some(t.id.clone()),
                    ip: t.ip.clone(),
                    port: Some(t.port),
                    name: Some(t.name.clone()),
                    transport: Some(t.transport.clone()),
                    serial: t.serial.clone(),
                })
            });
        let settings = Settings {
            auto_connect: self.auto_connect,
            last_target,
            update_frequency: self.update_frequency.clone(),
            update_notify: self.update_notify,
            update_skipped_version: self.update_skipped_version.clone(),
            update_last_check: self.update_last_check,
        };
        if let Some(parent) = self.settings_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(raw) = serde_json::to_string_pretty(&settings) {
            let _ = std::fs::write(&self.settings_path, raw);
        }
    }

    /* --------------------------- Interface IPC ------------------------ */

    async fn emit_initial_snapshot(&mut self) {
        self.emit_status().await;
        self.emit_devices().await;
        self.emit_virtual_cam().await;
        self.bridge
            .send_event("camcore:auto", vec![json!(self.auto_connect)])
            .await;
        self.emit_update(false, false).await;
        self.bridge.send_event("camcore:active", vec![self.active_json()]).await;
        if let Some(active) = &self.active {
            if let Some(status) = &active.producer_status {
                self.bridge.send_event("camcore:producer-status", vec![status.clone()]).await;
            }
            if let Some(layout) = &active.stream_layout {
                self.bridge.send_event("camcore:stream-orientation", vec![layout.clone()]).await;
            }
        }
    }

    async fn handle_bridge_request(&mut self, req: BridgeRequest) {
        let id = req.id;
        if req.method == "__client_connected" {
            self.emit_initial_snapshot().await;
            // Logo apos conectar, dispara o pareamento automatico (USB tem prioridade).
            if self.auto_connect && !self.user_disconnected && self.active.is_none() && self.connecting.is_none() {
                self.maybe_auto_connect().await;
            }
            self.maybe_check_update(false).await;
            return;
        }
        if req.method == "enableVirtualCam" {
            self.start_enable_virtual_cam(id).await;
            return;
        }
        let result = self.dispatch_request(&req).await;
        if let Some(id) = id {
            self.bridge.send_response(id, result).await;
        }
    }

    async fn dispatch_request(&mut self, req: &BridgeRequest) -> Result<Value, String> {
        let params = &req.params;
        match req.method.as_str() {
            "getState" => Ok(self.state_json()),
            "getLocalInfo" => Ok(json!({
                "ips": local_addresses(),
                "wsPort": WS_PORT,
                "discoveryPort": DISCOVERY_PORT,
                "hostname": hostname(),
            })),
            "connect" => {
                let target_value = params.get("target").cloned().unwrap_or(Value::Null);
                let resolved = self.resolve_target(&target_value);
                let Some(device) = resolved else {
                    return Err("Endereço inválido".into());
                };
                self.user_disconnected = false;
                self.manual_selection = true;
                let res = self.connect_to_device(device.clone(), true).await?;
                let mut value = res;
                value["target"] = json!({
                    "id": device.id,
                    "name": device.name,
                    "ip": device.ip,
                    "port": device.port,
                    "transport": device.transport,
                });
                Ok(value)
            }
            "connectManual" => {
                let raw = params.get("value").and_then(|v| v.as_str()).unwrap_or("");
                let Some(device) = parse_manual_target(raw) else {
                    return Err("Informe um IPv4, IPv6 ou endereço ws:// válido.".into());
                };
                self.user_disconnected = false;
                self.manual_selection = true;
                let res = self.connect_to_device(device.clone(), true).await?;
                let mut value = res;
                value["target"] = json!({
                    "id": device.id,
                    "name": device.name,
                    "ip": device.ip,
                    "port": device.port,
                    "transport": device.transport,
                });
                Ok(value)
            }
            "disconnect" => {
                self.user_disconnected = true;
                self.manual_selection = false;
                self.next_reconnect_token += 1;
                self.locked_target = None;
                self.save_settings();
                self.close_socket(Some("Desconectado pelo usuário"), false).await;
                Ok(Value::Null)
            }
            "setAutoConnect" => {
                let value = params.get("value").and_then(|v| v.as_bool()).unwrap_or(false);
                self.auto_connect = value;
                self.user_disconnected = false;
                self.manual_selection = false;
                if self.auto_connect {
                    self.locked_target = None;
                    self.maybe_auto_connect().await;
                }
                self.save_settings();
                self.bridge.send_event("camcore:auto", vec![json!(self.auto_connect)]).await;
                Ok(Value::Null)
            }
            "refresh" => {
                self.send_discovery().await;
                self.trigger_adb_sweep();
                self.emit_devices().await;
                Ok(Value::Null)
            }
            "setStreamAspect" => Ok(Value::Null),
            "control" => {
                if let Some(payload) = params.get("payload") {
                    if payload.is_object() {
                        self.send_control(payload);
                    }
                }
                Ok(Value::Null)
            }
            "ackFrame" => {
                self.pending_video = (self.pending_video - 1).max(0);
                Ok(Value::Null)
            }
            "checkUpdate" => {
                let manual = params
                    .get("manual")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                self.maybe_check_update(manual).await;
                Ok(Value::Null)
            }
            "downloadUpdate" => {
                self.start_update_download().await?;
                Ok(Value::Null)
            }
            "setUpdateFrequency" => {
                let value = params
                    .get("value")
                    .and_then(|v| v.as_str())
                    .unwrap_or("daily");
                if !matches!(value, "daily" | "weekly" | "monthly" | "never") {
                    return Err("Frequência de atualização inválida".into());
                }
                self.update_frequency = value.to_string();
                self.save_settings();
                self.emit_update(false, false).await;
                if value != "never" {
                    self.maybe_check_update(false).await;
                }
                Ok(Value::Null)
            }
            "setUpdateNotify" => {
                let value = params
                    .get("value")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                self.update_notify = value;
                self.save_settings();
                self.emit_update(false, false).await;
                Ok(Value::Null)
            }
            "skipUpdate" => {
                let version = params
                    .get("version")
                    .and_then(|v| v.as_str())
                    .map(String::from)
                    .or_else(|| self.update_release.as_ref().map(|r| r.version.clone()));
                if let Some(version) = version {
                    self.update_skipped_version = Some(version);
                    self.save_settings();
                }
                Ok(Value::Null)
            }
            "openExternal" => {
                if let Some(url) = params.get("url").and_then(|v| v.as_str()) {
                    if url.starts_with("http://") || url.starts_with("https://") {
                        self.open_external(url);
                    }
                }
                Ok(Value::Null)
            }
            "openReadme" => {
                self.open_readme();
                Ok(Value::Null)
            }
            "shutdownSession" => {
                self.quitting = true;
                self.send_json_ws(json!({"type": "shutdown_session"}));
                self.cleanup().await;
                self.bridge.quit();
                Ok(Value::Null)
            }
            "closeApp" => {
                self.quitting = true;
                self.cleanup().await;
                self.bridge.quit();
                Ok(Value::Null)
            }
            other => Err(format!("Comando desconhecido: {other}")),
        }
    }

    fn resolve_target(&self, target: &Value) -> Option<Device> {
        match target {
            Value::String(s) => {
                if let Some(found) = self.devices.get(s) {
                    return Some(found.clone());
                }
                let lower = s.to_lowercase();
                if lower.starts_with("usb:") || lower.starts_with("wifi:") || lower.starts_with("manual:") {
                    return None;
                }
                parse_manual_target(s)
            }
            Value::Object(map) => {
                if let Some(id) = map.get("id").and_then(|v| v.as_str()) {
                    if let Some(found) = self.devices.get(id) {
                        return Some(found.clone());
                    }
                }
                if let Some(ip) = map.get("ip").and_then(|v| v.as_str()) {
                    let port = map.get("port").and_then(|v| v.as_u64()).unwrap_or(WS_PORT as u64) as u16;
                    return Some(Device {
                        id: map
                            .get("id")
                            .and_then(|v| v.as_str())
                            .map(String::from)
                            .unwrap_or_else(|| format!("manual:{ip}:{port}")),
                        name: map
                            .get("name")
                            .and_then(|v| v.as_str())
                            .map(String::from)
                            .unwrap_or_else(|| format!("IP {ip}")),
                        ip: ip.to_string(),
                        port,
                        transport: map
                            .get("transport")
                            .and_then(|v| v.as_str())
                            .unwrap_or("manual")
                            .to_string(),
                        serial: map.get("serial").and_then(|v| v.as_str()).map(String::from),
                        version: None,
                        last_seen: now_ms(),
                    });
                }
                None
            }
            _ => None,
        }
    }

    fn open_external(&self, url: &str) {
        let url = url.to_string();
        tokio::spawn(async move {
            let mut cmd = TokioCommand::new("xdg-open");
            cmd.arg(url);
            cmd.kill_on_drop(true);
            let _ = timeout(Duration::from_millis(5000), cmd.status()).await;
        });
    }

    fn open_readme(&self) {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(path) = std::env::var("CAMCORE_README") {
            candidates.push(PathBuf::from(path));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("README.md"));
            }
        }
        candidates.push(PathBuf::from("/opt/Camcore Client V1.15/README.md"));
        candidates.push(PathBuf::from("/opt/Camcore Client V1.14/README.md"));
        candidates.push(PathBuf::from("README.md"));
        for candidate in candidates {
            if candidate.exists() {
                let path = candidate.to_string_lossy().to_string();
                let _ = std::process::Command::new("xdg-open").arg(path).spawn();
                return;
            }
        }
        self.open_external("https://github.com/Solmus/Camcore-Suite#readme");
    }

    async fn cleanup(&mut self) {
        self.quitting = true;
        self.next_reconnect_token += 1;
        self.connecting = None;
        self.active = None;
        self.active_token.store(0, Ordering::Release);
        self.stop_virtual_cam().await;
        self.stop_preview();
        self.remove_all_forwards();
    }
}

fn toggle_open_path(path: PathBuf) {
    tokio::spawn(async move {
        let mut cmd = TokioCommand::new("xdg-open");
        cmd.arg(&path);
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        cmd.kill_on_drop(true);
        let _ = timeout(Duration::from_millis(8000), cmd.status()).await;
    });
}

async fn ws_task(
    token: u64,
    url: String,
    mut out_rx: mpsc::UnboundedReceiver<TMsg>,
    ev_tx: mpsc::UnboundedSender<AppEvent>,
    audio: AudioPlayer,
    audio_bytes: Arc<AtomicU64>,
    active_token: Arc<AtomicU64>,
) {
    let request = match url.as_str().into_client_request() {
        Ok(req) => req,
        Err(err) => {
            let _ = ev_tx.send(AppEvent::WsConnectFailed { token, error: err.to_string() });
            return;
        }
    };
    let stream = match timeout(Duration::from_millis(9000), tokio_tungstenite::connect_async(request)).await {
        Ok(Ok((stream, _response))) => stream,
        Ok(Err(err)) => {
            let _ = ev_tx.send(AppEvent::WsConnectFailed { token, error: err.to_string() });
            return;
        }
        Err(_) => {
            let _ = ev_tx.send(AppEvent::WsConnectFailed {
                token,
                error: "Tempo limite de conexão esgotado".into(),
            });
            return;
        }
    };
    if ev_tx.send(AppEvent::WsConnected { token }).is_err() {
        return;
    }
    let (mut sink, mut stream) = stream.split();
    let mut last_pong = Instant::now();
    let mut heartbeat = interval(Duration::from_millis(5000));
    heartbeat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut reason = String::new();
    loop {
        tokio::select! {
            out = out_rx.recv() => {
                match out {
                    Some(msg) => {
                        if let Err(err) = sink.send(msg).await {
                            reason = err.to_string();
                            break;
                        }
                    }
                    None => {
                        let _ = sink.close().await;
                        break;
                    }
                }
            }
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(msg)) => match msg {
                        TMsg::Text(text) => {
                            let _ = ev_tx.send(AppEvent::WsText { token, text: text.as_str().to_string() });
                        }
                        TMsg::Binary(bin) => {
                            if bin.len() >= 2 && bin[0] == MEDIA_AUDIO {
                                // Áudio não passa pela fila de eventos do controlador
                                // (que também processa vídeo/câmera virtual): vai
                                // direto para o player dedicado, minimizando a latência.
                                if active_token.load(Ordering::Acquire) == token {
                                    let payload = &bin[1..];
                                    audio_bytes
                                        .fetch_add(payload.len() as u64, Ordering::Relaxed);
                                    audio.enqueue_pcm(payload.to_vec());
                                }
                            } else {
                                let _ = ev_tx
                                    .send(AppEvent::WsBinary { token, data: bin.to_vec() });
                            }
                        }
                        TMsg::Ping(payload) => {
                            let _ = sink.send(TMsg::Pong(payload)).await;
                        }
                        TMsg::Pong(_) => {
                            last_pong = Instant::now();
                        }
                        TMsg::Close(_) => {
                            reason = "Conexão encerrada pelo servidor".into();
                            break;
                        }
                        _ => {}
                    },
                    Some(Err(err)) => {
                        reason = err.to_string();
                        break;
                    }
                    None => {
                        reason = "Conexão encerrada".into();
                        break;
                    }
                }
            }
            _ = heartbeat.tick() => {
                if last_pong.elapsed() > Duration::from_millis(20000) {
                    reason = "Servidor não respondeu ao heartbeat".into();
                    break;
                }
                if let Err(err) = sink.send(TMsg::Ping(Vec::new().into())).await {
                    reason = err.to_string();
                    break;
                }
            }
        }
    }
    let _ = ev_tx.send(AppEvent::WsClosed { token, reason });
}

fn load_settings() -> Settings {
    let parse = |p: &Path| -> Option<Settings> {
        let raw = std::fs::read_to_string(p).ok()?;
        serde_json::from_str::<Settings>(&raw).ok()
    };
    if let Some(s) = parse(&settings_path()) {
        return s;
    }
    for legacy in legacy_settings_paths() {
        if let Some(s) = parse(&legacy) {
            return s;
        }
    }
    Settings::default()
}
