# Camcore Suite V1.12 — Guia de Uso e Compilação

## Visão Geral
O **Camcore Suite** transforma seu smartphone Android em uma webcam e microfone de baixa latência para Linux (OBS Studio, Google Meet, Zoom, Discord), operando via **USB (ADB)** ou **Wi-Fi (Rede Local)**.

## Como Usar
1. **No Android:** Abra o **Camcore Server V1.12** (captura nativa H.264 por hardware; pode trocar de app, usar split screen ou bloquear a tela que ele continua transmitindo; use o botão de lua no topo para apagar a tela e poupar bateria).
2. **No Linux:** Abra o **Camcore Client V1.12**. Ele detecta automaticamente o celular conectado via USB ou na mesma rede Wi-Fi.
3. **OBS / Chamadas:** Clique na engrenagem e ative a **Câmera Virtual** (`/dev/video10`). Selecione **Camcore Camera** no seu software de vídeo.

## Atalhos e Controles
- **Toque na tela:** Oculta ou exibe toda a HUD.
- **AF (ao lado do microfone):** Aciona o foco automático contínuo na câmera do smartphone.
- **Auto Rotação:** Detecta automaticamente a orientação vertical ou horizontal do smartphone.
- **Encerrar (botão vermelho no final):** Exibe confirmação e encerra ambos os aplicativos (Linux e Android) sem reconexão automática.

## Instaladores (V1.12)

Os arquivos prontos estão em `dist/V1.12/`:

- `camcore_client_V1.12.deb` — Ubuntu/Debian
- `camcore_client_V1.12.rpm` — Fedora/openSUSE
- `camcore_client_V1.12.AppImage` — qualquer distro
- `camcore_client_V1.12.sh` — instalador standalone autocontido

Aplicativos Android em `dist/android/` e `dist/android-client/`:

- `dist/android/Camcore_server_V1.12.apk` — Camcore Server (câmera), Android 7.0+ (API 24), versão 1.12. Captura nativa Camera2/MediaCodec em H.264 (baixa latência, sem B-frames), áudio PCM contínuo e envio binário direto aos consumidores; continua transmitindo em segundo plano, split screen e tela bloqueada com serviço em primeiro plano.
- `dist/android/Camcore_server_V1.11.apk` — versão 1.11 anterior (captura WebView/MJPEG)
- `dist/android/Camcore-Suite-V1.10.apk` — versão 1.10 anterior
- `dist/android-client/Camcore-Client-V1.10.apk` — Camcore Client para Android (recebe vídeo/áudio e controla o servidor), Android 7.0+ (API 24), versão 1.10

Instruções detalhadas: `dist/V1.12/INSTALACAO-V1.12.md`. Notas de build e validação: `BUILD-PROCESS-V1.12.md`.

## Compilação (OpenCode / Terminal)
### 1. Cliente Linux
```bash
cd linux-client
npm install
npm run build:linux
```
Gera `.deb`, `.rpm` e `.AppImage` em `linux-client/dist/`.

Para gerar o instalador `.sh` autocontido:
```bash
cp build/installer.sh.in dist/camcore_client_V1.12.sh
cat dist/camcore_client_V1.12.AppImage >> dist/camcore_client_V1.12.sh
chmod 755 dist/camcore_client_V1.12.sh
```

### 2. Servidor Android (.apk)
```bash
cd android-server
gradle assembleDebug
```

### 3. Cliente Android (.apk)
```bash
cd android-client
./gradlew assembleRelease
```
Gera `android-client/app/build/outputs/apk/release/app-release.apk`
(cópia de distribuição em `dist/android-client/Camcore-Client-V1.10.apk`).

## Solução de problemas

Se o aplicativo não abrir após instalar, veja a seção
**"Se o aplicativo não abrir"** em `dist/V1.12/INSTALACAO-V1.12.md`.
O V1.12 mantém os nomes novos de pacote, atalho e ícone e remove resíduos das
versões anteriores durante a instalação.
