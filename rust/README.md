# Camcore Suite V1.15 — implementação em Rust

Este diretório contém a implementação em Rust da V1.15:

- **`client/`** — Camcore Client nativo em **Rust + GTK4** (sem WebKitGTK/Tauri),
  com interface GTK4 (preview de vídeo, conexão, áudio, resolução incluindo 2K,
  câmera virtual), backend de descoberta UDP, WebSocket, ADB/USB, câmera virtual
  (`/dev/video10`) e preview H.264 -> MJPEG via `ffmpeg`.
- **`server/`** — Camcore Server nativo em Rust: servidor WebSocket na porta
  `8765`, respondedor de descoberta UDP na `8766`, captura de vídeo V4L2 (ou
  fonte de teste `testsrc2`) codificada em H.264 Annex-B e áudio PCM 48 kHz via
  `ffmpeg`.

## Compilar

```bash
source ~/.local/bin/livecore-build-env   # sysroot GTK4 no ambiente de build
export PATH="$HOME/.cargo/bin:$PATH"
cd rust
cargo build --release -p camcore-client -p camcore-server
```

Binários gerados em `rust/target/release/`:

- `camcore-client`
- `camcore-server`

## Executar

```bash
# Cliente (interface gráfica)
./target/release/camcore-client

# Servidor headless (captura em /dev/video0, ou testsrc2 se não existir)
./target/release/camcore-server
```

Variáveis de ambiente úteis:

| Variável | Componente | Descrição |
|---|---|---|
| `CAMCORE_WS_PORT` | ambos | Porta WebSocket (padrão `8765`) |
| `CAMCORE_DISCOVERY_PORT` | ambos | Porta UDP de descoberta (padrão `8766`) |
| `CAMCORE_V4L2_DEVICE` | cliente | Dispositivo da câmera virtual (padrão `/dev/video10`) |
| `GSK_RENDERER` | cliente | Renderizador GTK4; o cliente usa `cairo` por padrão para baixo consumo de RAM e aceita sobrescrita (ex.: `gl` ou `vulkan`) |
| `CAMCORE_DEVICE_NAME` | servidor | Nome exibido na descoberta/status |
| `CAMCORE_VIDEO_DEVICE` | servidor | Dispositivo V4L2 de entrada; use `test` para `testsrc2` |
| `CAMCORE_AUDIO_INPUT` | servidor | `silence` (padrão), `pulse`, `alsa` ou `lavfi:...` |

## Protocolo

Compatível com o servidor Android V1.13/V1.14/V1.15 e com clientes anteriores:

- A V1.15 atualiza as versões do cliente/servidor Rust para `1.15.0` e migra
  automaticamente as configurações salvas em `camcore-client-v1.14` e
  `Camcore Client V1.13`.

- Descoberta UDP: `{magic:"camcore", type:"discover"}` -> `{magic:"camcore",
  type:"offer", name, deviceId, ip, port, version:2}`.
- WebSocket `ws://host:8765` (consumidor) recebe `server_hello`, `status` JSON e
  frames binários `[tipo][payload]`: `1` MJPEG, `2` PCM s16le 48 kHz mono,
  `3` H.264 Annex-B (Access Unit).
- Controles textuais: `resolution`, `fps`, `switch_camera`, `toggle_video`,
  `toggle_audio`, `auto_rotate`, `flip_h`, `flip_v`, `fit`, `autofocus`.
- `shutdown_session` encerra a sessão.

## Interface do cliente

A interface é nativa em Rust + GTK4 (`src/ui.rs`), comunicando-se com o backend
(`src/controller.rs`) por canais em memória (`src/bridge.rs`), sem WebKitGTK,
Tauri ou servidor HTTP local. O áudio PCM é reproduzido por um player leve em
thread separada (`src/audio.rs`) via PipeWire, PulseAudio, ALSA ou ffplay.
