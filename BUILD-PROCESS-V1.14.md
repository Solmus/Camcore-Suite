# Camcore Suite V1.14 — processo de build e validação

Data: 2026-12-21 (atualizado em 2026-12-25)

## O que mudou em relação à V1.13

### Cliente Linux reescrito em Rust
- Novo workspace `rust/` com os crates `camcore-client` e `camcore-server`.
- `rust/client`: cliente em **Rust + GTK4 nativo**, sem Electron/Node e sem
  WebKitGTK/Tauri.
  - Interface nativa em `rust/client/src/ui.rs`: preview de vídeo via
    `gdk-pixbuf`, status, painéis de conexão/ajustes, controles, áudio e modais.
  - Comunicação backend/UI por canais em memória (`rust/client/src/bridge.rs`),
    eliminando o servidor HTTP/WebSocket local e o WebView.
  - Backend de descoberta UDP, WebSocket, ADB/USB, câmera virtual
    (`/dev/video10`), preview H.264 -> MJPEG e chamadas ao `ffmpeg`.
  - Player de áudio PCM leve em `rust/client/src/audio.rs`.
  - Resolução **2K (2560x1440)** adicionada ao seletor do cliente e ao suporte
    de servidor (`rust/server` e `android-server/NativeCapture.kt`).
- `rust/server`: servidor headless em Rust com WebSocket `8765`, descoberta UDP
  `8766`, captura V4L2 (`/dev/video0`) ou `testsrc2`, H.264 Annex-B e áudio PCM
  48 kHz mono via `ffmpeg`, compatível com o protocolo Camcore v2.
- `rust/client/src/controller.rs`: mantém descoberta, conexão, preview,
  câmera virtual e limpeza de processos; a UI GTK4 preserva a proporção do vídeo
  com `GtkPicture` (`ContentFit::Contain`).

### Empacotamento
- `tools/package-v1.14.sh`: gera `dist/V1.14/client` e `dist/V1.14/server` com
  `.deb`, `.rpm`, `.AppImage`, instaladores `.sh`, binário avulso do servidor,
  ícones, documentação, tarballs de código-fonte e `SHA256SUMS`.
- Limpeza de instalações antigas (`V1.13`, `V1.12`, `V1.10`, V1.0.x) nos
  scripts `postinst`/instalador.
- Configuração de `v4l2loopback` em `/dev/video10` e grupo `video`.
- Unidade systemd `camcore-server.service` e `/etc/default/camcore-server`.

### Android
- `android-server`: `versionCode=14`, `versionName="1.14"`, captura nativa
  Camera2/MediaCodec em H.264, assinado com a mesma chave da V1.13.
- `android-client`: mantido em `versionCode=13` / `versionName="1.13"`.

### Documentação
- `README.md` atualizado para V1.14.
- `dist/V1.14/README.md`, `dist/V1.14/client/INSTALACAO-V1.14.md` e
  `dist/V1.14/server/INSTALACAO-V1.14.md`.

## Comandos de build

### Cliente e servidor Linux (Rust)
```bash
source ~/.local/bin/livecore-build-env
export PATH="$HOME/.cargo/bin:$PATH"
cd rust
cargo build --release -p camcore-client -p camcore-server
```
Saídas em `rust/target/release/camcore-client` e `rust/target/release/camcore-server`.

### Empacotamento
```bash
tools/package-v1.14.sh
```

### Android Server (release assinado)
```bash
cd android-server
./gradlew assembleRelease --offline
```
- `applicationId`: `com.camcore.suite`
- Saída: `android-server/app/build/outputs/apk/release/app-release.apk`
  copiada para `dist/V1.14/server/Camcore_server_V1.14.apk`.

## Distribuição
- `dist/V1.14/README.md`
- `dist/V1.14/client/`: `camcore_client_V1.14.{deb,rpm,AppImage,sh,png,svg}`,
  `camcore_client_V1.14_src.tar.gz`, `INSTALACAO-V1.14.md`, `SHA256SUMS`.
- `dist/V1.14/server/`: `Camcore_server_V1.14.apk`,
  `camcore_server_V1.14.{deb,rpm,sh}` (e binário avulso `camcore_server_V1.14`),
  `camcore_server_V1.14_src.tar.gz`, `camcore-server.service`,
  `camcore-server.default`, `INSTALACAO-V1.14.md`, `SHA256SUMS`.

## Validação executada (2026-12-21)
- `sha256sum -c SHA256SUMS` OK em `dist/V1.14/client/` e `dist/V1.14/server/`.
- `dpkg-deb -f` confirma `Package: camcore-client`, `Version: 1.14.0` e
  `Package: camcore-server`, `Version: 1.14.0`.
- APK assinado verificado com `apksigner verify --print-certs`; certificado
  SHA-256 `11dd2399336a8d9d344213edfb6c5f83ef8eddca43c2d050987994adf0d7f0cf`
  (mesma chave da V1.13).
- Payload embutido nos instaladores `.sh` com SHA-256 idêntico ao AppImage do
  cliente e ao binário do servidor; templates validados com `bash -n`.
- Autoajuste de janela validado com smartphone conectado em modo retrato:
  stream 720x1280 resultou em janela de conteúdo 518x920 (mesma proporção 9:16).
- `rust/target/` e binários de release sem extensão não são versionados
  (`.gitignore`); os artefatos finais ficam anexados à GitHub Release `v1.14`.
