# Camcore Client V1.15 (Rust) — instaladores

Gerado em 2026-12-26. Reescrito em **Rust + GTK4 nativo**, sem
WebKitGTK/Tauri, reduzindo o consumo de RAM e mantendo o mesmo protocolo do
servidor Android/Camcore Server. Inclui a resolução **2K (2560x1440)**, a
interface GTK4 renovada (dock inferior em duas linhas responsivas, ícones
vetoriais e janela redimensionável, com preview preenchendo ou ajustando à
janela) e o caminho de áudio de baixa latência (captura Android em blocos de
20 ms, fila curta no cliente e reprodução via PipeWire/PulseAudio).

## Arquivos desta pasta

| Arquivo | Uso |
|---|---|
| `camcore_client_V1.15.deb` | Ubuntu, Debian, Linux Mint, Pop!_OS, Zorin |
| `camcore_client_V1.15.rpm` | Fedora, openSUSE, RHEL, Rocky, AlmaLinux |
| `camcore_client_V1.15.AppImage` | Qualquer distro (executa sem instalar) |
| `camcore_client_V1.15.sh` | Instalador standalone (AppImage embutido, não precisa de FUSE/rede) |
| `camcore_client_V1.15.png` / `.svg` | Ícone/logo do aplicativo |
| `camcore_client_V1.15_src.tar.gz` | Código-fonte Rust completo (cliente + servidor + UI) |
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
sudo apt install ./camcore_client_V1.15.deb
```

### Fedora / openSUSE (.rpm)
```bash
sudo dnf install ./camcore_client_V1.15.rpm
# openSUSE: sudo zypper install ./camcore_client_V1.15.rpm
```

### Instalador standalone (.sh)
```bash
bash camcore_client_V1.15.sh
```
Para desinstalar: `sudo bash camcore_client_V1.15.sh --uninstall`.

### AppImage (sem instalar)
```bash
chmod +x camcore_client_V1.15.AppImage
./camcore_client_V1.15.AppImage
```

## Abrir pelo menu

Pesquise por **Camcore** ou **webcam**. O atalho usa:

```ini
Name=Camcore Client V1.15
Exec="/opt/Camcore Client V1.15/camcore-client" %U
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
   "/opt/Camcore Client V1.15/camcore-client"
   ```
2. Verifique dependências:
   ```bash
   ldd "/opt/Camcore Client V1.15/camcore-client" | grep -i 'not found'
   ```
3. Atualize caches do menu/ícones:
   ```bash
   sudo update-desktop-database /usr/share/applications
   sudo gtk-update-icon-cache -f -t /usr/share/icons/hicolor
   ```

## Novidades da V1.15

- **Proteção contra superaquecimento no Android**: apagamento automático da
  tela após inatividade, configurável em Configurações (Desligado, 30 s, 1 min,
  2 min ou 5 min; padrão 1 min). Ao apagar, o app libera o timeout do painel
  para o Android desligar a tela, oculta o preview e pausa a renderização,
  mantendo câmera, áudio e rede ativos com menos calor e consumo de bateria.
- **Versão V1.15**: cliente/servidor Rust e servidor Android atualizados para
  V1.15, mantendo compatibilidade com o protocolo Camcore v2 e atualização por
  cima da V1.14.

- **Cliente Linux reescrito em Rust + GTK4 nativo**, sem Electron/Node e sem
  WebKitGTK/Tauri: binário menor e menor consumo de RAM, com interface GTK4
  nativa (preview de vídeo, conexão, áudio e câmera virtual).
- **Resolução 2K (2560x1440)** adicionada ao seletor de resolução do cliente e
  ao servidor Android/Rust, entre 1080p e 4K.
- **Servidor Linux em Rust** (`dist/V1.15/server/`): WebSocket 8765,
  descoberta UDP 8766, captura V4L2 (ou `testsrc2`) em H.264 Annex-B e áudio
  PCM 48 kHz via `ffmpeg`, compatível com o protocolo do servidor Android.
- **Servidor Android V1.15 (APK)** em
  `dist/V1.15/server/Camcore_server_V1.15.apk`: captura nativa
  Camera2/MediaCodec, assinado com a mesma chave da V1.13.
- **Interface GTK4 responsiva**: barra inferior em duas linhas com ícones
  vetoriais desenhados em Cairo, textos e ícones que se adaptam à largura da
  janela (densidades compacta/miniatura), janela redimensionável e preview que
  preenche a área (**Preencher**) ou se ajusta sem cortes (**Ajustar**).
- **Áudio de baixa latência**: captura do microfone Android em blocos de 20 ms
  (`VOICE_RECOGNITION`, fallback `MIC`), envio direto pelo WebSocket ao
  player PCM dedicado no cliente (sem passar pela UI), fila curta de ~43 ms com
  descarte de atraso, pipe reduzido e backend `pw-play`/`paplay`/`aplay`/`ffplay`.
- **Preview e câmera virtual estáveis**: sincronização no primeiro IDR do
  H.264, leitura e escrita em tarefas separadas no ffmpeg e flags de baixa
  latência sem quebrar streams Android sem SPS/PPS inicial.
- Mantém descoberta automática, USB via ADB, reconexão, câmera virtual
  `v4l2loopback`, preview H.264 -> MJPEG, estatísticas e todos os controles
  (resolução, FPS, câmera, vídeo, microfone, rotação, flip, fit, autofoco).

## Integridade

Confira com:
```bash
sha256sum -c SHA256SUMS
```
