# Camcore Client V1.16 (Rust) — instaladores

Gerado em 2026-12-27. Reescrito em **Rust + GTK4 nativo**, sem
WebKitGTK/Tauri, reduzindo o consumo de RAM e mantendo o mesmo protocolo do
servidor Android/Camcore Server. Inclui a resolução **2K (2560x1440)**, a
interface GTK4 renovada (dock inferior em duas linhas responsivas, ícones
vetoriais e janela redimensionável, com preview preenchendo ou ajustando à
janela) e o caminho de áudio de baixa latência (captura Android em blocos de
20 ms, fila curta no cliente e reprodução via PipeWire/PulseAudio).

## Arquivos desta pasta

| Arquivo | Uso |
|---|---|
| `camcore_client_V1.16.deb` | Ubuntu, Debian, Linux Mint, Pop!_OS, Zorin |
| `camcore_client_V1.16.rpm` | Fedora, openSUSE, RHEL, Rocky, AlmaLinux |
| `camcore_client_V1.16.AppImage` | Qualquer distro (executa sem instalar) |
| `camcore_client_V1.16.sh` | Instalador standalone (AppImage embutido, não precisa de FUSE/rede) |
| `camcore_client_V1.16.png` / `.svg` | Ícone/logo do aplicativo |
| `camcore_client_V1.16_src.tar.gz` | Código-fonte Rust completo (cliente + servidor + UI) |
| `SHA256SUMS` | Conferência de integridade |

O cliente usa as bibliotecas do sistema **GTK 4** (`libgtk-4-1`) e
`gdk-pixbuf` e chama `ffmpeg` (preview e câmera virtual) e `adb` (USB).
Para o áudio, usa `pw-play` (PipeWire) com fallback automático para
`paplay` (PulseAudio), `aplay` (ALSA) ou `ffplay`. A interface é nativa em
Rust + GTK4, sem WebKitGTK. O pós-instalação configura o `v4l2loopback` em
`/dev/video10`.

## Instalação recomendada

### Ubuntu / Debian (.deb)
```bash
sudo apt install ./camcore_client_V1.16.deb
```

### Fedora / openSUSE (.rpm)
```bash
sudo dnf install ./camcore_client_V1.16.rpm
# openSUSE: sudo zypper install ./camcore_client_V1.16.rpm
```

### Instalador standalone (.sh)
```bash
bash camcore_client_V1.16.sh
```
Para desinstalar: `sudo bash camcore_client_V1.16.sh --uninstall`.

### AppImage (sem instalar)
```bash
chmod +x camcore_client_V1.16.AppImage
./camcore_client_V1.16.AppImage
```

## Abrir pelo menu

Pesquise por **Camcore** ou **webcam**. O atalho usa:

```ini
Name=Camcore Client V1.16
Exec="/opt/Camcore Client V1.16/camcore-client" %U
Icon=com.camcore.client
StartupWMClass=com.camcore.client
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
   "/opt/Camcore Client V1.16/camcore-client"
   ```
2. Verifique dependências:
   ```bash
   ldd "/opt/Camcore Client V1.16/camcore-client" | grep -i 'not found'
   ```
3. Atualize caches do menu/ícones:
   ```bash
   sudo update-desktop-database /usr/share/applications
   sudo gtk-update-icon-cache -f -t /usr/share/icons/hicolor
   ```

## Novidades da V1.16

- **Atualizações no cliente Linux**: nova seção **Atualizações** em
  Configurações com frequência de verificação (Diariamente, Semanalmente,
  Mensalmente ou Nunca), opção **Avisar sobre novas versões**, botão
  **Procurar atualização agora**, **Baixar e instalar atualização** e
  **Baixar arquivo de instalação** (abre a release oficial no GitHub).
- **Popup de nova versão**: mostra versão instalada, versão disponível e as
  novidades da release, com **Agora não** (dispensa aquela versão) e
  **Atualizar**. Nada é baixado ou instalado sem confirmação.
- **Download verificado**: usa apenas HTTPS do repositório oficial
  `Solmus/Camcore-Suite`, valida o SHA-256 do arquivo contra a release e, no
  AppImage em execução, substitui o arquivo de forma atômica. Em `.deb`/`.rpm`
  abre o instalador do sistema; em `.sh` salva em `Downloads` para execução
  manual.
- **Ícone na dock do GNOME corrigido**: atalho `.desktop`, `StartupWMClass` e
  ícones agora usam o mesmo app id `com.camcore.client` da janela GTK4.
- **Versão V1.16**: cliente/servidor Rust e servidor Android atualizados para
  V1.16, mantendo compatibilidade com o protocolo Camcore v2 e as
  configurações salvas da V1.15/V1.14.
- **Servidor Android V1.16 (APK)** em
  `dist/V1.16/server/Camcore_server_V1.16.apk`: `versionCode 16`, assinado com
  a mesma chave da V1.13, mantendo a proteção contra superaquecimento
  (apagamento automático da tela) e a captura nativa Camera2/MediaCodec.
- Mantém descoberta automática, USB via ADB, reconexão, câmera virtual
  `v4l2loopback`, preview H.264 -> MJPEG, resolução 2K, áudio de baixa latência
  e todos os controles (resolução, FPS, câmera, vídeo, microfone, rotação,
  flip, fit, autofoco).

## Integridade

Confira com:
```bash
sha256sum -c SHA256SUMS
```
