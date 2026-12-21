# Camcore Suite V1.14 (Rust) — Guia de Uso e Compilação

## Visão Geral
O **Camcore Suite** transforma seu smartphone Android em uma webcam e microfone de baixa latência para Linux (OBS Studio, Google Meet, Zoom, Discord), operando via **USB (ADB)** ou **Wi-Fi (Rede Local)**.

Na V1.14 o **cliente Linux** e o **servidor Linux** foram reescritos em **Rust** (cliente com Tauri 2 + WebKitGTK), mantendo a mesma interface visual (`shared-ui/index.html` / `linux-client/ui/index.html`) e o mesmo protocolo do servidor Android.

## Como Usar
1. **No Android:** Abra o **Camcore Server V1.14** (captura nativa H.264 por hardware; pode trocar de app, usar split screen ou bloquear a tela que ele continua transmitindo; use o botão de lua no topo para apagar a tela e poupar bateria).
2. **No Linux:** Abra o **Camcore Client V1.14**. Ele detecta e pareia automaticamente o celular conectado via USB ou na mesma rede Wi-Fi, sincronizando a resolução e o FPS atuais do smartphone com os controles do PC (e vice-versa).
3. **OBS / Chamadas:** Clique na engrenagem e ative a **Câmera Virtual** (`/dev/video10`). Selecione **Camcore Camera** no seu software de vídeo.

Também é possível usar o **Camcore Server V1.14 para Linux** (Rust, headless), que captura de `/dev/video0` (ou `testsrc2` para teste) e serve em `ws://0.0.0.0:8765` com descoberta UDP `8766`.

## Atalhos e Controles
- **Toque na tela:** Oculta ou exibe toda a HUD.
- **AF (ao lado do microfone):** Aciona o foco automático contínuo na câmera do smartphone.
- **Auto Rotação:** Detecta automaticamente a orientação vertical ou horizontal do smartphone.
- **Encerrar (botão vermelho no final):** Exibe confirmação e encerra ambos os aplicativos (Linux e Android) sem reconexão automática.

## Novidades da V1.14
- **Cliente Linux em Rust (Tauri 2 + WebKitGTK)**, sem Electron/Node: binário nativo menor e a mesma interface HTML/CSS/JS original, com a ponte `window.electronAPI` sobre WebSocket local autenticado.
- **Servidor Linux em Rust**: WebSocket 8765, descoberta UDP 8766, captura V4L2 (ou `testsrc2`) em H.264 Annex-B e áudio PCM 48 kHz via `ffmpeg`.
- **Servidor Android V1.14 (APK)**: captura nativa Camera2/MediaCodec, assinado com a mesma chave da V1.13.
- **Janela autoajustável**: ao conectar, a janela do cliente se ajusta automaticamente à proporção do vídeo recebido (retrato ou paisagem), sem deixar bordas pretas laterais.
- Mantém descoberta automática, USB via ADB, reconexão, câmera virtual `v4l2loopback`, preview H.264 -> MJPEG, estatísticas e todos os controles (resolução, FPS, câmera, vídeo, microfone, rotação, flip, fit, autofoco).

## Instaladores (V1.14)

Os arquivos prontos estão em `dist/V1.14/`:

### Cliente Linux (`dist/V1.14/client/`)
- `camcore_client_V1.14.deb` — Ubuntu/Debian
- `camcore_client_V1.14.rpm` — Fedora/openSUSE
- `camcore_client_V1.14.AppImage` — qualquer distro
- `camcore_client_V1.14.sh` — instalador standalone autocontido
- `camcore_client_V1.14_src.tar.gz` — código-fonte Rust completo
- `INSTALACAO-V1.14.md` e `SHA256SUMS`

### Servidor (`dist/V1.14/server/`)
- `Camcore_server_V1.14.apk` — Camcore Server para Android 7.0+ (API 24)
- `camcore_server_V1.14.deb` — servidor Linux (Rust) para Ubuntu/Debian
- `camcore_server_V1.14.rpm` — servidor Linux (Rust) para Fedora/openSUSE
- `camcore_server_V1.14.sh` — instalador standalone do servidor Linux
- `camcore_server_V1.14` — binário avulso do servidor
- `camcore_server_V1.14_src.tar.gz` — código-fonte Rust completo
- `INSTALACAO-V1.14.md` e `SHA256SUMS`

Instruções detalhadas: `dist/V1.14/client/INSTALACAO-V1.14.md` e
`dist/V1.14/server/INSTALACAO-V1.14.md`. Notas de build e validação:
`BUILD-PROCESS-V1.14.md`.

## Compilação (OpenCode / Terminal)

### 1. Cliente e servidor Linux (Rust)
```bash
source ~/.local/bin/livecore-build-env   # sysroot GTK/WebKitGTK no ambiente de build
export PATH="$HOME/.cargo/bin:$PATH"
cd rust
cargo build --release -p camcore-client -p camcore-server
```

Binários gerados em `rust/target/release/` (`camcore-client` e `camcore-server`).
Para empacotar `.deb`, `.rpm`, `.AppImage`, `.sh`, ícones e checksums:
```bash
tools/package-v1.14.sh
```

### 2. Servidor Android (.apk)
```bash
cd android-server
./gradlew assembleRelease --offline
```
Gera `android-server/app/build/outputs/apk/release/app-release.apk`
(cópia de distribuição em `dist/V1.14/server/Camcore_server_V1.14.apk`).

### 3. Cliente Android (.apk)
```bash
cd android-client
./gradlew assembleRelease --offline
```
Gera `android-client/app/build/outputs/apk/release/app-release.apk`
(cópia de distribuição em `dist/android-client/Camcore-Client-V1.13.apk`).

## Solução de problemas

Se o aplicativo não abrir após instalar, veja as seções de solução de problemas em
`dist/V1.14/client/INSTALACAO-V1.14.md` e `dist/V1.14/server/INSTALACAO-V1.14.md`.
A V1.14 mantém os nomes novos de pacote, atalho e ícone e remove resíduos das
versões anteriores durante a instalação.
