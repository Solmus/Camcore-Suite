# Camcore Suite V1.12 — processo de build e validação

Data: 2026-12-16

## O que mudou em relação ao V1.11

### Servidor Android (camcore-server V1.12)

- Captura nativa em Kotlin (`NativeCapture.kt`):
  - Camera2 -> `SurfaceTexture` (OES) -> EGL/OpenGL (rotação, flip, letterbox) ->
    `MediaCodec` H.264 (AVC Baseline, sem B-frames, keyframe ~1 s).
  - Saída normalizada para Annex-B; SPS/PPS anexados antes dos keyframes;
    cada access unit enviado como binário WebSocket tipo 3.
  - `AudioRecord` PCM16 mono 48 kHz contínuo em thread própria, binário tipo 2.
  - Envio binário direto do Kotlin para os consumidores do `CamcoreWsServer`,
    sem passar por WebView/JS.
- `MainActivity.kt`:
  - Instancia `NativeCapture`, integra status nativo e repassa controles remotos
    (`resolution`, `fps`, `switch_camera`, `toggle_video`, `toggle_audio`,
    `flip_h`, `flip_v`, `auto_rotate`, `autofocus`) diretamente ao pipeline nativo.
  - `index.html` Android mantém apenas UI/bridge; não usa mais `getUserMedia`,
    `MediaStreamTrackProcessor`, canvas, JPEG ou Web Audio no Android.
  - Permissões de câmera/microfone continuam sendo solicitadas.
- `BackgroundService.kt`: serviço em primeiro plano (`camera|microphone`), wake
  lock parcial e Wi-Fi lock para manter a captura com tela apagada/em segundo plano.
- `AndroidManifest.xml`: permissões e serviço em primeiro plano atualizados;
  ícone de notificação `ic_notification.xml`.

### Cliente Linux (camcore-client V1.12, versão 1.12.0)

- Recebe H.264 no binário tipo 3 (mantém fallback MJPEG tipo 1).
- Câmera virtual:
  - `ffmpeg -f h264` -> filtro `scale`/`pad` -> `-f v4l2 -pix_fmt yuv420p /dev/video10`.
  - Formato do `v4l2loopback` definido uma vez ao iniciar e mantido fixo
    (ex.: 720x1280 YU12 30 fps); trocas de resolução no celular (480p/720p/1080p)
    apenas escalam/padronizam o quadro, sem alterar o formato anunciado ao OBS.
- Preview da UI com segundo `ffmpeg` leve (H.264 -> MJPEG, 8 fps, 640 px de largura).
- Descoberta UDP, ADB/USB, Wi-Fi e áudio PCM (tipo 2) mantidos.
- `package.json`: `name=camcore-client`, `version=1.12.0`,
  `productName=Camcore Client V1.12`, `executableName=camcore-client`,
  `artifactName=camcore_client_V1.12.${ext}`.
- `build/installer.sh.in`: instalador standalone V1.12 (limpa resíduos das
  versões antigas, instala em `/opt/Camcore Client V1.12`, cria atalho/ícone).
- `tools/release.sh`: versão padrão `v1.12`, reconhece `Camcore_server_V1.12.apk`
  e `camcore_client_V1.12.AppImage` (com fallback para os nomes antigos).

## Comandos

### Android Server (release assinado)

```bash
cd android-server
./gradlew assembleRelease --offline
```

- `applicationId`: `com.camcore.suite`
- `versionCode`: `12` / `versionName`: `1.12`
- `minSdk`: 24 (Android 7.0) / `targetSdk`: 34
- Assinatura: `android-server/keystore.properties` + `keystore/camcore-release.jks`
  (fora do Git); certificado SHA-256
  `11:DD:23:99:33:6A:8D:9D:34:42:13:ED:FB:6C:5F:83:EF:8E:DD:CA:43:C2:D0:50:98:79:94:AD:F0:D7:F0:CF`.

Saída: `android-server/app/build/outputs/apk/release/app-release.apk`, copiada para
`dist/android/Camcore_server_V1.12.apk`.

### Cliente Linux

```bash
cd linux-client
npx electron-builder --linux AppImage deb --x64
# RPM (wrapper rpmbuild do Flatpak org.flatpak.Builder):
TMPDIR=$HOME/.cache/camcore-rpm-tmp PATH=$HOME/.cache/camcore-rpmwrap:$PATH \
  npx electron-builder --linux rpm --x64

# Instalador .sh autocontido:
cp build/installer.sh.in dist/camcore_client_V1.12.sh
cat dist/camcore_client_V1.12.AppImage >> dist/camcore_client_V1.12.sh
chmod 755 dist/camcore_client_V1.12.sh
```

Saídas em `linux-client/dist/`:
`camcore_client_V1.12.AppImage`, `.deb`, `.rpm` e `.sh`.

## Distribuição

- `dist/V1.12/`: `camcore_client_V1.12.{deb,rpm,AppImage,sh,png,svg}`,
  `INSTALACAO-V1.12.md` e `SHA256SUMS`.
- `dist/android/`: `Camcore_server_V1.12.apk` (e versões anteriores V1.11/V1.10),
  com `SHA256SUMS` atualizado.
- `dist/android-client/`: `Camcore-Client-V1.10.apk` com `SHA256SUMS`.

## Validação executada (2026-12-16)

### APK

- `apksigner verify --print-certs` OK; certificado SHA-256
  `11dd2399336a8d9d344213edfb6c5f83ef8eddca43c2d050987994adf0d7f0cf`.
- Instalado no POCO 22101320G (`b54150c5`) com
  `adb install -r`: `versionCode=12`, `versionName=1.12`.
- WebSocket (`measure3.js` via `adb forward tcp:18790 tcp:8765`), 720p, tela acesa:
  - vídeo H.264 (binário tipo 3): 29,1 fps, 233/233 quadros únicos, 8 keyframes em 8 s;
  - áudio PCM (binário tipo 2): 22,9 pkt/s;
  - status nativo: `codec=h264`, `720x1280`, `rotation=90`, `videoReady/audioReady=true`.
- Tela apagada (`mWakefulness=Dozing`), 720p:
  - 29,0 fps, 174/174 quadros únicos, 22,2 pkt/s de áudio, 6 keyframes em 6 s;
  - quadro capturado de `/dev/video10` com imagem válida (720x1280).

### Cliente Linux + câmera virtual

- Instalado em `/opt/Camcore Client V1.12` e executado com
  `--no-sandbox --ozone-platform-hint=auto`, conectado ao aparelho via
  `adb forward tcp:18765 tcp:8765`.
- `/dev/video10` (`Camcore Virtual Cam`): 720x1280, `YU12`, 30 fps; dois `ffmpeg`
  do cliente ativos (v4l2 + preview MJPEG) e quadros distintos a cada captura.
- Troca 720p -> 480p -> 720p com o cliente conectado/OBS potencialmente lendo:
  formato do `/dev/video10` permaneceu 720x1280 `YU12` 30 fps, sem queda dos
  processos do cliente e com captura de quadros válidos após cada troca.

### Pacotes e integridade

- `.deb`: `dpkg-deb -I` confirma `Package: camcore-client`, `Version: 1.12.0`.
- `.rpm` gerado pelo `electron-builder` (`EXIT=0`).
- `.sh`: sintaxe de `installer.sh.in` validada com `bash -n`; payload embutido
  (a partir do marcador `__CAMCORE_PAYLOAD_BELOW__`) com SHA-256 idêntico ao
  `camcore_client_V1.12.AppImage` (`4e1e0645...f2fa4ddd`).
- `sha256sum -c SHA256SUMS` OK em `dist/V1.12/` e em `dist/android/`.

## Correção de latência e qualidade (pós-validação, 2026-12-16)

Feedback em uso real: no Linux o vídeo chegava com ~1 s de atraso e a
qualidade caiu em relação às versões MJPEG (V1.10/V1.11).

### Causas

1. O `ffmpeg` do cliente Linux decodificava H.264 com os threads padrão
   (frame threading): o decoder segura vários quadros antes de emitir, o que
   foi medido em ~730 ms de mediana (picos de ~1,7 s) só na saída do decoder.
2. `CamcoreWsServer.broadcastBinary` descartava o quadro quando
   `hasBufferedData()` era verdadeiro. Em MJPEG (V1.11) isso era inofensivo,
   mas em H.264 o descarte de um P-frame corrompe o GOP até o próximo keyframe,
   gerando artefatos e travamentos no decoder.
3. Bitrate do encoder H.264 em ~0,12 bit/pixel (720p30 ~3,3 Mbps), perfil
   Baseline (sem CABAC) e preview do cliente em 640 px com `-q:v 6`.

### Correções

- `linux-client/main.js`:
  - câmera virtual: decoder com `-threads 1 -flags low_delay` e saída com
    `-fps_mode passthrough` (mantém o formato fixo do v4l2loopback);
  - preview: decoder de baixa latência, até 960 px no maior lado (sem
    upscaling), 10 fps, `-q:v 3` e `-flush_packets 1`;
  - não descarta mais P-frames H.264: em backpressure real reinicia o
    decoder e re-sincroniza no próximo IDR; handlers de `exit`/`error` do
    ffmpeg protegidos contra eventos do processo antigo.
- `android-server` (`NativeCapture.kt`):
  - bitrate ~0,20 bit/pixel com piso de 2 Mbps e teto de 16 Mbps
    (720p30 ~5,5 Mbps, 1080p30 ~12,4 Mbps); modo CBR quando o encoder suporta;
  - perfil High (CABAC) com fallback automático para Baseline.
- `android-server` (`MainActivity.kt`):
  - `broadcastBinary` não descarta mais quadros H.264/áudio por
    `hasBufferedData()`.

### Medição após a correção (POCO b54150c5, USB/adb forward, 720p)

- Decodificação no cliente: **p50 ~72 ms, p90 ~78 ms**, sem quadros
  descartados (`framesSent == framesOut`), CPU ~11-13% por ffmpeg.
- Stream: 29,8 fps, 5,48 Mbps, áudio 23,5 pkt/s, keyframes ~1/s;
  `ffprobe` confirma `High`, 720x1280, decodificação sem erros.
- Troca 720p -> 480p -> 720p com o cliente rodando: `/dev/video10` permaneceu
  720x1280 YU12 e os mesmos processos ffmpeg seguiram ativos.
- APK reinstalado no aparelho (`profile=high mode=cbr bitrate=5529600`).
- Pacotes `.AppImage`, `.deb`, `.rpm` e `.sh` regenerados em `linux-client/dist/`
  e copiados para `dist/V1.12/`, com `SHA256SUMS` atualizado; APK atualizado em
  `dist/android/` e `dist/android/SHA256SUMS`.


## Correção de espelhamento e preview (2026-12-16, pós-feedback)

- O `SurfaceTexture` do Camera2 já espelha a câmera frontal. O servidor
  agora aplica `flip_h` por cima desse espelhamento (`cfg.flipH xor front`),
  fazendo a câmera frontal iniciar **não espelhada** (imagem legível para
  webcam); o botão de espelhar continua alternando.
- O cliente Android V1.12 passou a decodificar H.264 via WebCodecs
  (`h264-decoder.js`), com fallback JPEG, e sincroniza `flipH`/`flipV` pelo
  status do servidor, resetando uma vez por conexão um flip deixado por sessão
  anterior.
- Preview do cliente Linux voltou à resolução nativa do stream (até 1280 px,
  30 fps, MJPEG `-q:v 2`). A câmera virtual continua recebendo o H.264 720p30
  original em `/dev/video10` (YU12).
- `tools/release.sh` passou a publicar e validar também o APK cliente
  (`dist/android-client/Camcore-Client-V1.12.apk`).
