#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod controller;
mod ffmpeg;
mod net;

use std::sync::atomic::AtomicU64;
use std::sync::Arc;

use bridge::{BridgeRequest, BridgeShared};
use controller::{AppEvent, Controller};
use serde_json::Value;
use tauri::Manager;
use tokio::sync::{mpsc, Mutex};
use uuid::Uuid;

fn main() {
    let bridge_token = Uuid::new_v4().simple().to_string();
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel::<BridgeRequest>();
    let (ev_tx, ev_rx) = mpsc::unbounded_channel::<AppEvent>();
    let (ff_tx, mut ff_rx) = mpsc::unbounded_channel::<ffmpeg::FfmpegEvent>();

    let shared = Arc::new(BridgeShared {
        token: bridge_token.clone(),
        cmd_tx: cmd_tx.clone(),
        out: Mutex::new(None),
        next_conn: AtomicU64::new(1),
    });

    let close_tx = cmd_tx.clone();
    let token_for_setup = bridge_token.clone();
    let shared_for_setup = shared.clone();
    let ev_tx_setup = ev_tx.clone();
    let ev_tx_ff = ev_tx.clone();

    tauri::Builder::default()
        .setup(move |app| {
            let listener = tauri::async_runtime::block_on(async {
                tokio::net::TcpListener::bind("127.0.0.1:0").await
            })
            .map_err(|e| format!("não foi possível iniciar a ponte local: {e}"))?;
            let port = listener
                .local_addr()
                .map_err(|e| format!("não foi possível obter a porta da ponte: {e}"))?
                .port();

            let router = bridge::router(shared_for_setup.clone());
            tauri::async_runtime::spawn(async move {
                let _ = axum::serve(listener, router).await;
            });

            let url = format!("http://127.0.0.1:{port}/?token={token_for_setup}");
            if std::env::var("CAMCORE_BRIDGE_DEBUG").is_ok() {
                eprintln!("[bridge] {url}");
            }
            let window = tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::External(
                    url.parse().map_err(|e| format!("URL inválida: {e}"))?,
                ),
            )
            .title(net::APP_NAME)
            .inner_size(1120.0, 700.0)
            .min_inner_size(820.0, 560.0)
            .center()
            .build()
            .map_err(|e| format!("não foi possível abrir a janela: {e}"))?;

            // Intercepta o fechamento para encerrar ffmpeg e remover forwards ADB.
            window.on_window_event(move |event| {
                if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = close_tx.send(BridgeRequest {
                        id: None,
                        method: "closeApp".into(),
                        params: Value::Null,
                    });
                }
            });

            // Encaminha eventos do ffmpeg (câmera virtual/preview) ao controlador.
            tauri::async_runtime::spawn(async move {
                while let Some(ev) = ff_rx.recv().await {
                    if ev_tx_ff.send(AppEvent::Ffmpeg(ev)).is_err() {
                        break;
                    }
                }
            });

            let handle = app.handle().clone();
            let controller = tauri::async_runtime::block_on(Controller::new(
                handle,
                window,
                shared_for_setup.clone(),
                ev_tx_setup,
                ff_tx,
            ));
            tauri::async_runtime::spawn(async move {
                controller.run(cmd_rx, ev_rx).await;
                let _ = shared_for_setup;
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("erro ao iniciar Camcore Client V1.14")
        .run(|_app_handle, _event| {});
}
