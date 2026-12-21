use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::extract::ws::{Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::{mpsc, Mutex};

const INDEX_HTML: &str = include_str!("../ui/index.html");
const BRIDGE_JS: &str = include_str!("../ui/camcore-bridge.js");
const LOGO_SVG: &str = include_str!("../ui/logo.svg");
const LOGO_PNG: &[u8] = include_bytes!("../ui/logo.png");

#[derive(Debug, Clone)]
pub enum BridgeMessage {
    Text(String),
    Binary(Vec<u8>),
}

#[derive(Debug)]
pub struct BridgeRequest {
    pub id: Option<u64>,
    pub method: String,
    pub params: Value,
}

pub struct BridgeShared {
    pub token: String,
    pub cmd_tx: mpsc::UnboundedSender<BridgeRequest>,
    pub out: Mutex<Option<(u64, mpsc::UnboundedSender<BridgeMessage>)>>,
    pub next_conn: AtomicU64,
}

impl BridgeShared {
    pub async fn send(&self, msg: BridgeMessage) -> bool {
        let guard = self.out.lock().await;
        if let Some((_, tx)) = guard.as_ref() {
            tx.send(msg).is_ok()
        } else {
            false
        }
    }

    pub async fn send_text(&self, text: String) -> bool {
        self.send(BridgeMessage::Text(text)).await
    }

    pub async fn send_event(&self, event: &str, args: Vec<Value>) -> bool {
        let payload = json!({ "event": event, "args": args });
        self.send_text(payload.to_string()).await
    }

    /// Envia mídia para a UI: [tag=1][tipo][payload].
    pub async fn send_media(&self, media_type: u8, data: Vec<u8>) -> bool {
        let mut buf = Vec::with_capacity(2 + data.len());
        buf.push(1);
        buf.push(media_type);
        buf.extend_from_slice(&data);
        self.send(BridgeMessage::Binary(buf)).await
    }

    pub async fn send_response(&self, id: u64, result: Result<Value, String>) -> bool {
        let payload = match result {
            Ok(result) => json!({ "id": id, "ok": true, "result": result }),
            Err(error) => json!({ "id": id, "ok": false, "error": error }),
        };
        self.send_text(payload.to_string()).await
    }
}

pub fn router(shared: Arc<BridgeShared>) -> Router {
    Router::new()
        .route("/", get(serve_index))
        .route("/index.html", get(serve_index))
        .route("/camcore-bridge.js", get(serve_bridge_js))
        .route("/logo.svg", get(serve_logo_svg))
        .route("/logo.png", get(serve_logo_png))
        .route("/bridge", get(ws_handler))
        .with_state(shared)
}

fn bytes_response(content_type: &'static str, bytes: Vec<u8>) -> Response {
    let mut res = Response::new(axum::body::Body::from(bytes));
    res.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

async fn serve_index() -> Response {
    bytes_response("text/html; charset=utf-8", INDEX_HTML.as_bytes().to_vec())
}

async fn serve_bridge_js() -> Response {
    bytes_response("application/javascript; charset=utf-8", BRIDGE_JS.as_bytes().to_vec())
}

async fn serve_logo_svg() -> Response {
    bytes_response("image/svg+xml", LOGO_SVG.as_bytes().to_vec())
}

async fn serve_logo_png() -> Response {
    bytes_response("image/png", LOGO_PNG.to_vec())
}

async fn ws_handler(
    State(shared): State<Arc<BridgeShared>>,
    Query(params): Query<HashMap<String, String>>,
    ws: WebSocketUpgrade,
) -> Response {
    let token = params.get("token").map(String::as_str).unwrap_or("");
    if token != shared.token {
        return (StatusCode::UNAUTHORIZED, "token inválido").into_response();
    }
    ws.on_upgrade(move |socket| handle_socket(socket, shared))
}

async fn handle_socket(socket: WebSocket, shared: Arc<BridgeShared>) {
    let (mut sink, mut stream) = socket.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<BridgeMessage>();
    let conn_id = shared.next_conn.fetch_add(1, Ordering::SeqCst);
    *shared.out.lock().await = Some((conn_id, tx));

    let _ = shared.cmd_tx.send(BridgeRequest {
        id: None,
        method: "__client_connected".into(),
        params: Value::Null,
    });

    let writer = tokio::spawn(async move {
        while let Some(msg) = rx.recv().await {
            let ws_msg = match msg {
                BridgeMessage::Text(text) => WsMessage::Text(text.into()),
                BridgeMessage::Binary(bin) => WsMessage::Binary(bin.into()),
            };
            if sink.send(ws_msg).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = stream.next().await {
        match msg {
            WsMessage::Text(text) => {
                if let Some(req) = parse_request(text.as_str()) {
                    if shared.cmd_tx.send(req).is_err() {
                        break;
                    }
                }
            }
            WsMessage::Close(_) => break,
            _ => {}
        }
    }

    {
        let mut guard = shared.out.lock().await;
        if matches!(guard.as_ref(), Some((id, _)) if *id == conn_id) {
            *guard = None;
        }
    }
    let _ = writer.await;
}

fn parse_request(text: &str) -> Option<BridgeRequest> {
    let value: Value = serde_json::from_str(text).ok()?;
    let method = value.get("method")?.as_str()?.to_string();
    let id = value.get("id").and_then(|v| v.as_u64());
    let params = value.get("params").cloned().unwrap_or(Value::Null);
    Some(BridgeRequest { id, method, params })
}
