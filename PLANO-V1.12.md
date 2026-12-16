# Camcore Suite V1.12 — plano de execução e estado

Data: 2026-12-16

Objetivo: eliminar a dependência de WebView/getUserMedia/JPEG na captura do
servidor Android, migrar o vídeo para H.264 codificado por hardware (Camera2 +
MediaCodec) e atualizar o cliente Linux para decodificar H.264 e alimentar o
v4l2loopback em formato fixo. Isso resolve:
- congelamento da captura com tela apagada / app em segundo plano;
- alto uso de CPU/thread principal por canvas + JPEG no WebView;
- artefatos no OBS ao alternar 720p <-> 480p (formato fixo da câmera virtual).

## Estado inicial (V1.11)

- Servidor Android capturava via WebView: `getUserMedia` -> `MediaStreamTrackProcessor`
  -> canvas -> `toDataURL('image/jpeg')` -> WebSocket binário tipo 1.
- Áudio via Web Audio `ScriptProcessor` -> PCM16 -> WebSocket binário tipo 2.
- Watchdog JS reabria processador/câmera e agravava o problema em segundo plano.
- Cliente Linux recebia MJPEG (tipo 1), escrevia em `ffmpeg -f mjpeg` e trocava o
  formato do v4l2loopback quando a resolução do celular mudava; o OBS ficava com
  formato antigo e gerava imagem cortada/artefatos.

## Arquitetura V1.12

### Android Server (`com.camcore.suite`, versionCode 12, versionName "1.12")

- WebView continua apenas como UI/controles e mantém o papel de produtor de
  mensagens JSON (status/controle) no WebSocket local.
- Nova classe `NativeCapture.kt`:
  - Camera2 escolhe câmera (frontal/traseira) e tamanho suportado.
  - Superfície de câmera -> `SurfaceTexture` (OES) -> EGL/OpenGL rotaciona,
    espelha e envia para a superfície de entrada do `MediaCodec`.
  - `MediaCodec` cria H.264 (AVC), sem B-frames, baixa latência, keyframe ~1 s.
  - Buffer de saída normalizado para Annex-B; SPS/PPS anexados antes de
    keyframes; cada access unit vira binário WebSocket tipo 3.
  - `AudioRecord` PCM16 mono 48 kHz contínuo (independente do vídeo), binário
    tipo 2.
  - Envio binário diretamente do Kotlin para os consumidores do
    `CamcoreWsServer` (sem passar por JS/WebView).
- `MainActivity.kt`:
  - Instancia `NativeCapture` e repassa frames para `CamcoreWsServer`.
  - `CamcoreWsServer` ganha envio binário direto aos consumidores.
  - Controles remotos (`resolution`, `fps`, `switch_camera`, `toggle_video`,
    `toggle_audio`, `flip_h`, `flip_v`, `auto_rotate`, `autofocus`) aplicados
    nativamente; UI é sincronizada via `window.camcoreApplyRemoteControl`.
  - Status periódico nativo com `codec: "h264"`, `width`, `height`, fps, etc.
  - Orientação: `Display.rotation` + `sensorOrientation` definem rotação; ao
    girar a tela o encoder é reconfigurado para o tamanho adequado.
  - Permissões: continuam sendo solicitadas; captura inicia quando concedidas.
- `index.html` (Android):
  - Não usa mais `getUserMedia`, MSTP, canvas ou Web Audio no Android.
  - `startCamera`/controles chamam a bridge nativa.
  - Caminho de navegador (browser) preserva o pipeline antigo.
- Manter `BackgroundService` com foreground service `camera|microphone`,
  wake lock parcial e Wi-Fi lock.

### Linux Client (`camcore-client`, versão 1.12.0)

- Recebe H.264 no binário tipo 3.
- `ffmpeg` de câmera virtual:
  - entrada `-f h264`;
  - filtro `scale` + `pad` para um tamanho fixo definido uma vez ao iniciar;
  - saída `-f v4l2 -pix_fmt yuv420p /dev/video10`.
- O formato do v4l2loopback NÃO muda quando o celular troca 480p/720p/1080p:
  o cliente apenas escala/padroniza o quadro decodificado para o tamanho fixo.
  Se o OBS já estiver lendo o dispositivo, o formato atual é preservado.
- Preview da UI por um segundo `ffmpeg` leve (H.264 -> MJPEG em baixa taxa),
  sem depender de WebCodecs.
- Binário tipo 1 (MJPEG) continua aceito como fallback legado.
- Manter áudio PCM (tipo 2), descoberta UDP, ADB/USB e Wi-Fi.

### Compatibilidade e validação

- Manter MJPEG como fallback para APK/cliente antigos (cliente V1.12 aceita
  tipo 1 e tipo 3; servidor V1.12 envia apenas H.264).
- Testar:
  1. build release Android assinado e `versionCode=12`/`versionName=1.12`;
  2. instalação no POCO `b54150c5`;
  3. FPS/unique frames com tela acesa, apagada, split screen, home/voltar;
  4. áudio ~23 pkt/s contínuo;
  5. troca 480p <-> 720p (e 1080p se suportado) com OBS aberto, sem artefatos;
  6. encerramento explícito só por `shutdown_session` / botão vermelho;
  7. cliente Linux: `Camcore_client_V1.12` (AppImage, deb, rpm e .sh se possível),
     com hashes em `dist/`.

## Ordem de trabalho

1. [x] Salvar plano (este arquivo).
2. [x] Implementar `NativeCapture.kt`.
3. [x] Integrar `NativeCapture` em `MainActivity.kt` e `CamcoreWsServer`.
4. [x] Adaptar `index.html` Android para bridge nativa (sem WebView capture).
5. [x] Atualizar `linux-client/main.js` para H.264 + formato fixo v4l2 + preview.
6. [x] Atualizar versões/empacotamento (`build.gradle.kts`, `package.json`,
   scripts/instalador, READMEs).
7. [x] Compilar e instalar APK V1.12; testar no POCO com tela acesa/apagada.
8. [x] Compilar cliente Linux V1.12 e testar com OBS/câmera virtual.
9. [x] Copiar artefatos para `dist/`, gerar `SHA256SUMS`, revisar `git diff`.

## Estado final (2026-12-16)

- APK V1.12 assinado (`versionCode=12`, `versionName=1.12`), instalado no POCO
  `b54150c5`; validado por WebSocket: 29,1 fps (233/233 quadros únicos), áudio
  22,9 pkt/s, 8 keyframes em 8 s com tela acesa; 29,0 fps (174/174 únicos),
  22,2 pkt/s e 6 keyframes em 6 s com tela apagada (`Dozing`).
- Cliente Linux V1.12 instalado em `/opt/Camcore Client V1.12` e conectado;
  `/dev/video10` permaneceu 720x1280 YU12 30 fps nas trocas 720p -> 480p -> 720p,
  com quadros válidos após cada troca.
- Pacotes `.deb`, `.rpm`, `.AppImage` e `.sh` em `dist/V1.12/` com `SHA256SUMS`
  validado; `dist/android/SHA256SUMS` atualizado com o APK V1.12.
- Notas detalhadas de build/validação em `BUILD-PROCESS-V1.12.md`.

## Correção pós-validação (2026-12-16)

- Feedback: atraso de ~1 s e queda de qualidade no cliente Linux.
- Causa: frame threading padrão do `ffmpeg` no cliente (medido ~730 ms,
  picos ~1,7 s) + descarte de P-frames H.264 em `broadcastBinary`.
- Corrigido: `-threads 1 -flags low_delay` e `-fps_mode passthrough` no cliente,
  sem descarte de quadros H.264 no servidor/cliente, bitrate ~0,20 bit/pixel,
  perfil High com fallback e CBR quando suportado.
- Resultado medido: decodificação **p50 ~72 ms / p90 ~78 ms**, 29,8 fps,
  5,48 Mbps, áudio 23,5 pkt/s, sem quadros descartados; troca de resolução
  preservando `/dev/video10` 720x1280 YU12.
- Pacotes do cliente e APK regenerados em `dist/` com hashes atualizados.

## Comandos úteis

```bash
# Android release assinado
cd /home/unity/Downloads/Camcore_Suite_V1.10/android-server
./gradlew assembleRelease --offline

# Instalar no POCO
adb -s b54150c5 install -r app/build/outputs/apk/release/app-release.apk

# Medição WebSocket (script existente)
adb -s b54150c5 forward tcp:18790 tcp:8765
node /tmp/opencode/measure2.js 60

# Cliente Linux (dev)
cd /home/unity/Downloads/Camcore_Suite_V1.10/linux-client
node_modules/.bin/electron . --no-sandbox

# Cliente Linux (pacotes)
npx electron-builder --linux AppImage deb --x64
```

## Riscos/contingências

- Se `MediaCodec`/Camera2 não iniciar em algum aparelho, retornar erro claro no
  status nativo e manter o serviço/áudio conforme possível.
- Se o OBS segurar o dispositivo com formato diferente do desejado,
  `trySetVirtualCamFormat` falha; o cliente usa o formato atual e escala para
  ele (nunca escreve quadro de tamanho diferente do anunciado).
- Se a energia acabar, este arquivo + `git diff` contêm o plano e o estado.


## Ajustes pós-feedback do cliente Android/Linux

- Câmera frontal do servidor inicia sem espelhamento (flip aplicado sobre a
  matriz do SurfaceTexture); botão de flip continua alternando.
- Cliente Android V1.12 com H.264/WebCodecs, sincronização de flip e reset de
  estado residual por conexão.
- Preview Linux em resolução nativa (até 1280 px, 30 fps, MJPEG q2);
  câmera virtual permanece 720p30 H.264/YU12.
- Release v1.12 atualizada com APK cliente e servidor + instaladores Linux.
