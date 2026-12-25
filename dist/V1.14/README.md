# Camcore Suite V1.14 (Rust)

- **`client/`** — Camcore Client V1.14 em Rust + GTK4 nativo (interface leve,
  menor consumo de RAM, suporte a 2K): `.deb`, `.rpm`, `.AppImage`, `.sh`,
  ícones, documentação e `SHA256SUMS`.
- **`server/`** — Camcore Server V1.14: servidor Linux em Rust (WebSocket 8765 +
  descoberta UDP 8766 + captura H.264/PCM via ffmpeg) com `.deb`, `.rpm`,
  `.sh`, binário e unidade systemd; e o aplicativo Android
  `Camcore_server_V1.14.apk` (Camera2/MediaCodec nativo, Android 7.0+),
  documentação e `SHA256SUMS`.

Veja `client/INSTALACAO-V1.14.md` e `server/INSTALACAO-V1.14.md`.
O código-fonte fica em `rust/` na raiz do repositório.
