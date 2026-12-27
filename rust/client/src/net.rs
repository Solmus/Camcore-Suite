use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use std::time::{SystemTime, UNIX_EPOCH};

pub const WS_PORT: u16 = 8765;
pub const DISCOVERY_PORT: u16 = 8766;
pub const PROTOCOL_VERSION: u32 = 2;
pub const MEDIA_VIDEO: u8 = 1;
pub const MEDIA_AUDIO: u8 = 2;
pub const MEDIA_H264: u8 = 3;
pub const APP_NAME: &str = "Camcore Client V1.16";
pub const APP_VERSION: &str = "1.16.0";
pub const DEFAULT_VIRTUAL_DEVICE: &str = "/dev/video10";

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub fn hostname() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .unwrap_or_else(|| "linux".to_string())
}

pub fn normalize_ip(ip: &str) -> String {
    if let Some(rest) = ip.strip_prefix("::ffff:") {
        rest.to_string()
    } else {
        ip.to_string()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalAddress {
    pub name: String,
    pub address: String,
    pub family: String,
    #[serde(default)]
    pub netmask: String,
}

pub fn local_addresses() -> Vec<LocalAddress> {
    let mut result = Vec::new();
    let Ok(ifaces) = if_addrs::get_if_addrs() else {
        return result;
    };
    for iface in ifaces {
        match iface.addr {
            if_addrs::IfAddr::V4(v4) => {
                if v4.ip.is_loopback() {
                    continue;
                }
                result.push(LocalAddress {
                    name: iface.name,
                    address: normalize_ip(&v4.ip.to_string()),
                    family: "IPv4".into(),
                    netmask: v4.netmask.to_string(),
                });
            }
            if_addrs::IfAddr::V6(v6) => {
                if v6.ip.is_loopback() {
                    continue;
                }
                result.push(LocalAddress {
                    name: iface.name,
                    address: normalize_ip(&v6.ip.to_string()),
                    family: "IPv6".into(),
                    netmask: v6.netmask.to_string(),
                });
            }
        }
    }
    result
}

fn ipv4_to_u32(ip: &str) -> Option<u32> {
    match ip.parse::<std::net::Ipv4Addr>().ok()? {
        ip => Some(u32::from(ip)),
    }
}

pub fn broadcast_addresses() -> Vec<String> {
    let mut targets: Vec<String> = vec!["255.255.255.255".into(), "127.0.0.1".into()];
    let mut push = |value: String| {
        if !targets.contains(&value) {
            targets.push(value);
        }
    };
    for addr in local_addresses() {
        if addr.family != "IPv4" {
            continue;
        }
        let (Some(ip), Some(mask)) = (ipv4_to_u32(&addr.address), ipv4_to_u32(&addr.netmask)) else {
            continue;
        };
        let broadcast = (ip & mask) | !mask;
        push(std::net::Ipv4Addr::from(broadcast).to_string());
        push(addr.address.clone());
    }
    for extra in [
        "192.168.42.129",
        "192.168.42.1",
        "192.168.43.1",
        "192.168.137.1",
        "10.42.0.1",
    ] {
        push(extra.to_string());
    }
    targets
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub ip: String,
    pub port: u16,
    pub transport: String,
    #[serde(default)]
    pub serial: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub last_seen: u64,
}

impl Device {
    pub fn key(&self) -> String {
        format!("{}:{}", self.ip, self.port)
    }
}

pub fn target_url(device: &Device) -> String {
    let host = if device.ip.contains(':') {
        format!("[{}]", device.ip)
    } else {
        device.ip.clone()
    };
    format!("ws://{}:{}", host, device.port)
}

pub fn same_target(a: &Device, b: &Device) -> bool {
    if a.id == b.id {
        return true;
    }
    if !a.name.is_empty() && a.name == b.name {
        return true;
    }
    a.key() == b.key()
}

pub fn parse_manual_target(raw: &str) -> Option<Device> {
    let value = raw.trim();
    if value.is_empty() {
        return None;
    }
    if value.starts_with("ws://") || value.starts_with("wss://") {
        let rest = value
            .strip_prefix("ws://")
            .or_else(|| value.strip_prefix("wss://"))?;
        let authority = rest.split('/').next().unwrap_or(rest);
        let (host, port) = split_host_port(authority, WS_PORT)?;
        if host.is_empty() {
            return None;
        }
        return Some(Device {
            id: format!("manual:{host}:{port}"),
            name: format!("IP {host}"),
            ip: host,
            port,
            transport: "manual".into(),
            serial: None,
            version: None,
            last_seen: now_ms(),
        });
    }
    let (host, port) = split_host_port(value, WS_PORT)?;
    if host.is_empty() {
        return None;
    }
    let clean_host = host.trim_matches(|c| c == '[' || c == ']').to_string();
    Some(Device {
        id: format!("manual:{clean_host}:{port}"),
        name: format!("IP {clean_host}"),
        ip: clean_host,
        port,
        transport: "manual".into(),
        serial: None,
        version: None,
        last_seen: now_ms(),
    })
}

fn split_host_port(value: &str, default_port: u16) -> Option<(String, u16)> {
    if let Some(rest) = value.strip_prefix('[') {
        let end = rest.find(']')?;
        let host = rest[..end].to_string();
        let after = &rest[end + 1..];
        let port = if let Some(p) = after.strip_prefix(':') {
            p.parse::<u16>().ok()?
        } else {
            default_port
        };
        return Some((host, port));
    }
    let colons = value.matches(':').count();
    if colons == 1 {
        let (host, port_str) = value.split_once(':')?;
        let port = port_str.parse::<u16>().unwrap_or(default_port);
        Some((host.to_string(), port))
    } else {
        let host = value.to_string();
        if host.parse::<IpAddr>().is_err() && !host.contains('.') && colons == 0 && host.is_empty() {
            return None;
        }
        Some((host, default_port))
    }
}

pub fn remote_addr_ip(addr: &std::net::SocketAddr) -> String {
    normalize_ip(&addr.ip().to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedTarget {
    pub id: Option<String>,
    pub ip: String,
    pub port: Option<u16>,
    pub name: Option<String>,
    pub transport: Option<String>,
    pub serial: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(rename = "autoConnect", default = "default_true")]
    pub auto_connect: bool,
    #[serde(rename = "lastTarget", default)]
    pub last_target: Option<SavedTarget>,
    #[serde(rename = "updateFrequency", default = "default_update_frequency")]
    pub update_frequency: String,
    #[serde(rename = "updateNotify", default = "default_true")]
    pub update_notify: bool,
    #[serde(rename = "updateSkippedVersion", default)]
    pub update_skipped_version: Option<String>,
    #[serde(rename = "updateLastCheck", default)]
    pub update_last_check: u64,
}

fn default_true() -> bool {
    true
}

fn default_update_frequency() -> String {
    "daily".into()
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            auto_connect: true,
            last_target: None,
            update_frequency: default_update_frequency(),
            update_notify: true,
            update_skipped_version: None,
            update_last_check: 0,
        }
    }
}

pub fn settings_path() -> std::path::PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    base.join("camcore-client-v1.16").join("camcore-settings.json")
}

pub fn legacy_settings_paths() -> Vec<std::path::PathBuf> {
    let Some(base) = dirs::config_dir() else {
        return Vec::new();
    };
    vec![
        base.join("camcore-client-v1.15").join("camcore-settings.json"),
        base.join("camcore-client-v1.14").join("camcore-settings.json"),
        base.join("Camcore Client V1.13").join("camcore-settings.json"),
    ]
}
