# Camcore Client V1.10 — processo de build

Data: 2026-12-12

## O que mudou em relação ao V1.0.9

- Pacote renomeado para `camcore-client` (evita colisão com o pacote quebrado
  `camcore-linux-client` e com o antigo `camcore-suite`).
- Novos nomes de atalho/ícone: `camcore-client.desktop` e `camcore-client.png`.
- Instalação em `/opt/Camcore Client V1.10`.
- O pós-instalação remove resíduos de versões antigas:
  `/opt/Camcore Suite V1.0.9`, `camcore-suite.desktop`, `camcore-linux-client.desktop`,
  `/usr/local/bin/camcore-suite` e ícones antigos.
- Atalho do menu com `--no-sandbox` (abertura confiável), `StartupWMClass`,
  `NoDisplay=false`, `Terminal=false` e `Keywords` para busca no menu.
- Ícone/logo gerado em todos os tamanhos do hicolor (16 a 1024).
- Novos instaladores: `.deb`, `.rpm`, `.appimage` e `.sh` autocontido.

## Configuração

- `name`: `camcore-client`
- `version`: `1.10.0`
- `productName`: `Camcore Client V1.10`
- `executableName`: `camcore-client`
- `artifactName`: `camcore_client_V1.10.${ext}`
- Electron `45.6.1`, electron-builder `26.18.0`

## Comandos

```bash
cd linux-client
npx electron-builder --linux deb AppImage --x64
```

Para o RPM, o `rpmbuild` é necessário. Neste ambiente foi usado o `rpmbuild`
do Flatpak `org.flatpak.Builder` através de um wrapper:

```bash
mkdir -p ~/.cache/camcore-rpmwrap ~/.cache/camcore-rpm-tmp
cat > ~/.cache/camcore-rpmwrap/rpmbuild <<'EOF'
#!/bin/sh
exec flatpak run --command=rpmbuild org.flatpak.Builder "$@"
EOF
chmod +x ~/.cache/camcore-rpmwrap/rpmbuild

TMPDIR=$HOME/.cache/camcore-rpm-tmp \
PATH=$HOME/.cache/camcore-rpmwrap:$PATH \
npx electron-builder --linux rpm --x64
```

O instalador `.sh` é gerado com:

```bash
cp build/installer.sh.in dist/camcore_client_V1.10.sh
cat dist/camcore_client_V1.10.appimage >> dist/camcore_client_V1.10.sh
chmod 755 dist/camcore_client_V1.10.sh
```

## Saídas

- `linux-client/dist/camcore_client_V1.10.deb`
- `linux-client/dist/camcore_client_V1.10.rpm`
- `linux-client/dist/camcore_client_V1.10.appimage`
- `linux-client/dist/camcore_client_V1.10.sh`
- `android-server/app/build/outputs/apk/debug/app-debug.apk`
- `android-server/app/build/outputs/apk/release/app-release.apk`

Cópias para distribuição em `dist/V1.10/` (Linux) e `dist/android/` (APK),
com `SHA256SUMS` em cada pasta, além de `INSTALACAO-V1.10.md`.

## Android (APK V1.10)

- `applicationId`: `com.camcore.suite`
- `versionCode`: `10`
- `versionName`: `1.10`
- `minSdk`: 24 (Android 7.0) / `targetSdk`: 34

```bash
cd android-server
./gradlew assembleDebug     # APK de teste
./gradlew assembleRelease   # APK de release assinado
```

### Assinatura de release

O `app/build.gradle.kts` lê `android-server/keystore.properties` (fora do Git):

```properties
storeFile=keystore/camcore-release.jks
storePassword=***
keyAlias=camcore
keyPassword=***
```

- Keystore: `android-server/keystore/camcore-release.jks` (RSA 4096, validade 10000 dias).
- Certificado SHA-256: `11:DD:23:99:33:6A:8D:9D:34:42:13:ED:FB:6C:5F:83:EF:8E:DD:CA:43:C2:D0:50:98:79:94:AD:F0:D7:F0:CF`.
- Sem `keystore.properties`, o release é gerado **sem assinatura** (útil em CI).
- Backup da keystore/senha: `~/Downloads/Camcore_Backups/keystore/` — **não** versionar
  e **não** perder (sem ela não é possível atualizar o app mantendo a assinatura).

Saída: `android-server/app/build/outputs/apk/release/app-release.apk`, copiada para
`dist/android/Camcore-Suite-V1.10.apk`.

## Validação executada

- AppImage extraído com `--appimage-extract` e binário executado por 15 s sem
  encerrar (abertura OK em Wayland/GNOME; apenas aviso não fatal de Vulkan).
- `.deb` extraído com `dpkg-deb -x`; binário executado a partir do caminho real
  de instalação com `--no-sandbox --ozone-platform-hint=auto`.
- `dpkg-deb -I` confirma `Package: camcore-client`, `Version: 1.10.0`,
  `Conflicts/Replaces: camcore-suite, camcore-linux-client`.
- `.rpm` inspecionado com `rpm -qip` / `rpm -qlp`; scripts de pós-instalação
  contêm a limpeza de resíduos e a criação do atalho.
- Payload do `.sh` conferido por SHA-256 e extraído com sucesso.


## Android Client (APK V1.10)

Cliente consumidor para Android, baseado no cliente Linux (`linux-client`) e
na mesma interface/protocolo:

- Projeto: `android-client/`
- `applicationId`: `com.camcore.client` (coexiste com o servidor `com.camcore.suite`)
- `versionCode`: 10 / `versionName`: `1.10`
- `minSdk`: 24 / `targetSdk`: 34
- Descoberta UDP (`8766`), conexão WebSocket (`8765`), vídeo JPEG, áudio PCM,
  controles remotos e reconexão.
- Câmera virtual e USB/ADB não se aplicam ao Android (recurso exclusivo do Linux).

```bash
cd android-client
./gradlew assembleRelease
```

Release assinado reaproveita a keystore do servidor via
`android-server/keystore.properties` (mesmo certificado SHA-256
`11:DD:...:F0:CF`), com pacote próprio `com.camcore.client`.

Saída: `android-client/app/build/outputs/apk/release/app-release.apk`, copiada
para `dist/android-client/Camcore-Client-V1.10.apk` com `SHA256SUMS`.
