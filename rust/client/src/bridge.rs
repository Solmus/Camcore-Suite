use serde_json::{json, Value};
use tokio::sync::mpsc;

/// Eventos/mídia enviados do controlador para a interface GTK4.
#[derive(Debug, Clone)]
pub enum UiMessage {
    Text(String),
    Media { kind: u8, data: Vec<u8> },
    Quit,
}

#[derive(Debug)]
pub struct BridgeRequest {
    pub id: Option<u64>,
    pub method: String,
    pub params: Value,
}

/// Ponte leve (canais em memória) entre o backend Rust e a UI nativa GTK4.
/// Substitui o antigo servidor HTTP/WebSocket + WebKitGTK, reduzindo bastante
/// o consumo de RAM e removendo a dependência de WebKitGTK/Tauri.
#[derive(Clone)]
pub struct BridgeShared {
    tx: mpsc::UnboundedSender<UiMessage>,
}

impl BridgeShared {
    pub fn new() -> (Self, mpsc::UnboundedReceiver<UiMessage>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self { tx }, rx)
    }

    pub async fn send_event(&self, event: &str, args: Vec<Value>) -> bool {
        let payload = json!({ "event": event, "args": args });
        self.tx.send(UiMessage::Text(payload.to_string())).is_ok()
    }

    /// Envia mídia para a UI: tipo 1 = vídeo (JPEG), tipo 2 = áudio (PCM s16le).
    pub async fn send_media(&self, media_type: u8, data: Vec<u8>) -> bool {
        self.tx
            .send(UiMessage::Media {
                kind: media_type,
                data,
            })
            .is_ok()
    }

    pub async fn send_response(&self, id: u64, result: Result<Value, String>) -> bool {
        let payload = match result {
            Ok(result) => json!({ "id": id, "ok": true, "result": result }),
            Err(error) => json!({ "id": id, "ok": false, "error": error }),
        };
        self.tx.send(UiMessage::Text(payload.to_string())).is_ok()
    }

    pub fn quit(&self) {
        let _ = self.tx.send(UiMessage::Quit);
    }
}
