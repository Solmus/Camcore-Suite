# Camcore Client V1.14 (Rust) — instaladores

Gerado em 2026-12-21. Reescrito em **Rust + Tauri 2 (WebKitGTK)**, mantendo a
mesma interface visual do cliente Linux anterior e o mesmo protocolo do
servidor Android/Camcore Server.

## Arquivos desta pasta

| Arquivo | Uso |
|---|---|
| `camcore_client_V1.14.deb` | Ubuntu, Debian, Linux Mint, Pop!_OS, Zorin |
| `camcore_client_V1.14.rpm` | Fedora, openSUSE, RHEL, Rocky, AlmaLinux |
| `camcore_client_V1.14.AppImage` | Qualquer distro (executa sem instalar) |
| `camcore_client_V1.14.sh` | Instalador standalone (AppImage embutido, não precisa de FUSE/rede) |
| `camcore_client_V1.14.png` / `.svg` | Ícone/logo do aplicativo |
| `camcore_client_V1.14_src.tar.gz` | Código-fonte Rust completo (cliente + servidor + UI) |
| `SHA256SUMS` | Conferência de integridade |

O cliente usa as bibliotecas do sistema **GTK 3** e **WebKitGTK 4.1**
(`libwebkit2gtk-4.1-0`) e chama `ffmpeg` (preview e câmera virtual) e `adb`
(USB). O pós-instalação configura o `v4l2loopback` em `/dev/video10`.

## Instalação recomendada

### Ubuntu / Debian (.deb)
```bash
sudo apt install ./camcore_client_V1.14.deb
```

### Fedora / openSUSE (.rpm)
```bash
sudo dnf install ./camcore_client_V1.14.rpm
# openSUSE: sudo zypper install ./camcore_client_V1.14.rpm
```

### Instalador standalone (.sh)
```bash
bash camcore_client_V1.14.sh
```
Para desinstalar: `sudo bash camcore_client_V1.14.sh --uninstall`.

### AppImage (sem instalar)
```bash
chmod +x camcore_client_V1.14.AppImage
./camcore_client_V1.14.AppImage
```

## Abrir pelo menu

Pesquise por **Camcore** ou **webcam**. O atalho usa:

```ini
Name=Camcore Client V1.14
Exec="/opt/Camcore Client V1.14/camcore-client" %U
Icon=camcore-client
StartupWMClass=camcore-client
```

## Câmera virtual

O pós-instalação configura o `v4l2loopback` em `/dev/video10` e adiciona os
usuários ao grupo `video`. Se necessário:

```bash
sudo apt install v4l2loopback-dkms v4l2loopback-utils
sudo modprobe v4l2loopback video_nr=10 card_label="Camcore Virtual Cam" exclusive_caps=1
```

Depois selecione **Camcore Camera** no OBS, Google Meet, Zoom ou Discord.

## Solução de problemas

1. Rode pelo terminal para ver a mensagem real:
   ```bash
   camcore-client
   # ou
   "/opt/Camcore Client V1.14/camcore-client"
   ```
2. Verifique dependências:
   ```bash
   ldd "/opt/Camcore Client V1.14/camcore-client" | grep -i 'not found'
   ```
3. Atualize caches do menu/ícones:
   ```bash
   sudo update-desktop-database /usr/share/applications
   sudo gtk-update-icon-cache -f -t /usr/share/icons/hicolor
   ```

## Novidades da V1.14

- **Cliente Linux reescrito em Rust (Tauri 2 + WebKitGTK)**, sem Electron/Node:
  binário nativo menor, mesma interface HTML/CSS/JS original e a mesma ponte
  `window.electronAPI` (agora sobre WebSocket local autenticado).
- **Servidor Linux em Rust** (`dist/V1.14/server/`): WebSocket 8765,
  descoberta UDP 8766, captura V4L2 (ou `testsrc2`) em H.264 Annex-B e áudio
  PCM 48 kHz via `ffmpeg`, compatível com o protocolo do servidor Android.
- **Servidor Android V1.14 (APK)** em
  `dist/V1.14/server/Camcore_server_V1.14.apk`: captura nativa
  Camera2/MediaCodec, assinado com a mesma chave da V1.13.
- Mantém descoberta automática, USB via ADB, reconexão, câmera virtual
  `v4l2loopback`, preview H.264 -> MJPEG, estatísticas e todos os controles
  (resolução, FPS, câmera, vídeo, microfone, rotação, flip, fit, autofoco).

## Integridade

Confira com:
```bash
sha256sum -c SHA256SUMS
```
