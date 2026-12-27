# Changelog — Camcore Suite

As notas abaixo são voltadas ao usuário e devem ser curtas. A cada nova
versão, adicionar uma seção no topo e usar um recorte como notas da GitHub
Release e conteúdo da popup de atualização (ver `PLANO-V1.16.md`).

## V1.16 — 2026-12-27

### Linux (Rust)
- Nova seção **Atualizações** em Configurações: frequência **Diariamente**,
  **Semanalmente**, **Mensalmente** ou **Nunca**, chave **Avisar sobre novas
  versões**, botão **Procurar atualização agora**, **Baixar e instalar
  atualização** e **Baixar arquivo de instalação** (abre a release oficial no
  GitHub).
- Popup de nova versão com versão instalada, versão disponível e novidades da
  release, com **Agora não** (dispensa aquela versão) e **Atualizar**.
- O download só começa após confirmação e é verificado por SHA-256 contra a
  release oficial do GitHub.
- No AppImage em execução, a atualização substitui o arquivo de forma atômica;
  em `.deb`/`.rpm` abre o instalador do sistema; em `.sh` salva em `Downloads`.
- Corrigido o ícone do cliente na dock do GNOME usando o app id
  `com.camcore.client`.

### Servidor Android
- Atualizado para V1.16 (`versionCode 16`), mantendo as novidades e a
  assinatura da V1.15.

## V1.15 — 2026-12-26

### Servidor Android
- Adicionada a opção **Apagar tela sozinho** em Configurações: Desligado,
  30 s, 1 min (padrão), 2 min ou 5 min.
- Ao apagar a tela, o app agora libera o tempo do sistema para desligar o
  painel de verdade, oculta o preview e pausa a renderização nativa, mantendo
  câmera, microfone e transmissão ativos.
- Redução de calor e consumo de bateria em transmissões longas.
- APK atualizado para V1.15 (`versionCode 15`), assinado com a mesma chave das
  versões anteriores.

### Linux (Rust)
- Cliente e servidor atualizados para V1.15 (`1.15.0`).
- Migração automática das configurações salvas da V1.14/V1.13.

## V1.14 — 2026-12-25

### Linux (Rust)
- Cliente Linux reescrito em Rust + GTK4 nativo, sem Electron/Node e sem
  WebKitGTK/Tauri.
- Interface GTK4 responsiva, preview redimensionável e resolução **2K
  (2560x1440)**.
- Servidor Linux em Rust com WebSocket 8765, descoberta UDP 8766 e captura
  V4L2/ffmpeg em H.264 e PCM 48 kHz.
- Áudio de baixa latência com blocos de 20 ms e reprodução via PipeWire,
  PulseAudio, ALSA ou ffplay.

### Servidor Android
- Captura nativa Camera2/MediaCodec em H.264 e áudio PCM 48 kHz.
- Suporte à resolução 2K.
