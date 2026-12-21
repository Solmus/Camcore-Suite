# Camcore Suite V1.13 — processo de build e validação

Data: 2026-12-20

## O que mudou em relação ao V1.12

### Pareamento automático (cliente Linux e Android)
- `linux-client/main.js`:
  - ao abrir, procura servidor via USB (ADB) e Wi-Fi (UDP) e conecta
    automaticamente (USB tem prioridade sobre Wi-Fi);
  - o último destino salvo (`lockedTarget`) deixou de ser inserido na lista de
    dispositivos descobertos, evitando atraso/bloqueio quando o celular ou a
    rede mudou; ele fica apenas como fallback;
  - uma tentativa de conexão a um destino salvo que não está mais sendo
    descoberto pode ser substituída por um servidor recém-descoberto;
  - IP manual informado pelo usuário continua tendo prioridade e não é
    sobrescrito pelo pareamento automático.
- `android-client/app/src/main/assets/client-shim.js`: mesma lógica de
  pareamento automático e fallback para o último destino salvo.

### Resolução e FPS sincronizados nos dois sentidos
- `android-server/app/src/main/java/com/camcore/suite/NativeCapture.kt`:
  - registra a resolução real escolhida pela câmera (`streamResolution`) e o
    FPS efetivo suportado (`resolveFpsRange` sobre
    `CONTROL_AE_AVAILABLE_TARGET_FPS_RANGES`);
  - usa o tamanho real de captura para o encoder e reporta
    `resolution`, `fps`, `requestedResolution` e `requestedFps` no status.
- `android-server/app/src/main/java/com/camcore/suite/MainActivity.kt`:
  - envia `server_hello` ao novo consumidor e em seguida o status nativo atual
    com resolução/FPS efetivos;
  - `buildNativeStatusJson` usa a resolução/FPS reportados pelo nativo.
- `android-server/app/src/main/assets/index.html`:
  - aplica resolução/FPS recebidos do nativo aos seletores e ao status enviado
    aos clientes;
  - `applyProducerStatus` também sincroniza resolução/FPS.
- `linux-client/ui/index.html` e `android-client/app/src/main/assets/index.html`:
  - `applyProducerStatus` aplica `resolution`/`fps` recebidos do servidor aos
    seletores e ao `localStorage`, com fallback pela largura/altura do stream;
  - `syncSelectors` cria opção de FPS quando o valor efetivo não está na lista
    padrão (ex.: 24, 25, 48).
- `android-server/app/src/main/assets/index.html`: `camcoreNativeStatus`
  valida/persiste os valores efetivos e reenvia o status quando mudam.

### Versões
- `android-server`: `versionCode=13`, `versionName="1.13"`.
- `android-client`: `versionCode=13`, `versionName="1.13"`.
- `linux-client`: `version=1.13.0`, `Camcore Client V1.13`,
  `camcore_client_V1.13`; `build/after-install.sh`, `after-remove.sh` e
  `build/installer.sh.in` atualizados para V1.13 (limpam V1.12/V1.10).
- `tools/release.sh`: versão padrão `v1.13`.

## Comandos de build

### Android Server (release assinado)
```bash
cd android-server
./gradlew assembleRelease --offline
```
- `applicationId`: `com.camcore.suite`
- `versionCode=13` / `versionName=1.13`
- Saída: `android-server/app/build/outputs/apk/release/app-release.apk`
  copiada para `dist/android/Camcore_server_V1.13.apk`.

### Android Client (release assinado)
```bash
cd android-client
./gradlew assembleRelease --offline
```
- `applicationId`: `com.camcore.client`
- `versionCode=13` / `versionName=1.13`
- Saída: `android-client/app/build/outputs/apk/release/app-release.apk`
  copiada para `dist/android-client/Camcore-Client-V1.13.apk`.

### Cliente Linux
```bash
cd linux-client
npx electron-builder --linux AppImage deb --x64
TMPDIR=$HOME/.cache/camcore-rpm-tmp PATH=$HOME/.cache/camcore-rpmwrap:$PATH \
  npx electron-builder --linux rpm --x64

cp build/installer.sh.in dist/camcore_client_V1.13.sh
cat dist/camcore_client_V1.13.AppImage >> dist/camcore_client_V1.13.sh
chmod 755 dist/camcore_client_V1.13.sh
```
- `.deb`: `Package: camcore-client`, `Version: 1.13.0`.
- `.sh`: instalador standalone com AppImage embutido.

## Distribuição
- `dist/V1.13/`: `camcore_client_V1.13.{deb,rpm,AppImage,sh,png,svg}`,
  `INSTALACAO-V1.13.md` e `SHA256SUMS`.
- `dist/android/`: `Camcore_server_V1.13.apk` + `SHA256SUMS`.
- `dist/android-client/`: `Camcore-Client-V1.13.apk` + `SHA256SUMS`.

## Validação executada (2026-12-20)
- Builds Android server e client: `BUILD SUCCESSFUL` (`versionCode=13`,
  `versionName=1.13`).
- APKs assinados verificados com `apksigner verify --print-certs`; certificado
  SHA-256 `11dd2399336a8d9d344213edfb6c5f83ef8eddca43c2d050987994adf0d7f0cf`.
- Linux `electron-builder`: AppImage, deb e rpm gerados; `dpkg-deb -I` confirma
  `Package: camcore-client`, `Version: 1.13.0`.
- `installer.sh.in` validado com `bash -n`; payload do `.sh` com SHA-256
  idêntico ao `camcore_client_V1.13.AppImage`.
- `sha256sum -c SHA256SUMS` OK em `dist/V1.13/`, `dist/android/` e
  `dist/android-client/`.
