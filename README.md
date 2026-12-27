# Camcore Suite V1.16 (Rust) — Guia de Uso e Compilação

## Visão Geral
O **Camcore Suite** transforma seu smartphone Android em uma webcam e microfone de baixa latência para Linux (OBS Studio, Google Meet, Zoom, Discord), operando via **USB (ADB)** ou **Wi-Fi (Rede Local)**.

Na V1.16 o **cliente Linux** e o **servidor Linux** foram reescritos em **Rust** (cliente com **GTK4 nativo**, sem WebKitGTK/Tauri), mantendo o mesmo protocolo do servidor Android. A interface nativa reduz o consumo de RAM e inclui a resolução **2K (2560x1440)**.

## Como Usar
1. **No Android:** Abra o **Camcore Server V1.16** (captura nativa H.264 por hardware; pode trocar de app, usar split screen ou bloquear a tela que ele continua transmitindo; use o botão de lua no topo para apagar a tela e poupar bateria, ou configure o **apagamento automático** em Configurações).
2. **No Linux:** Abra o **Camcore Client V1.16**. Ele detecta e pareia automaticamente o celular conectado via USB ou na mesma rede Wi-Fi, sincronizando a resolução e o FPS atuais do smartphone com os controles do PC (e vice-versa).
3. **OBS / Chamadas:** Clique na engrenagem e ative a **Câmera Virtual** (`/dev/video10`). Selecione **Camcore Camera** no seu software de vídeo.

Também é possível usar o **Camcore Server V1.16 para Linux** (Rust, headless), que captura de `/dev/video0` (ou `testsrc2` para teste) e serve em `ws://0.0.0.0:8765` com descoberta UDP `8766`.

## Atalhos e Controles
- **Toque na tela:** Oculta ou exibe toda a HUD.
- **AF (ao lado do microfone):** Aciona o foco automático contínuo na câmera do smartphone.
- **Auto Rotação:** Detecta automaticamente a orientação vertical ou horizontal do smartphone.
- **Encerrar (botão vermelho no final):** Exibe confirmação e encerra ambos os aplicativos (Linux e Android) sem reconexão automática.

## Novidades da V1.16
- **Atualizações no cliente Linux**: em Configurações > Atualizações, escolha **Diariamente**, **Semanalmente**, **Mensalmente** ou **Nunca**, ative/desative **Avisar sobre novas versões**, use **Procurar atualização agora**, **Baixar e instalar atualização** ou **Baixar arquivo de instalação** (abre a release no GitHub).
- **Popup de nova versão** com versão instalada, versão disponível e novidades da release, com **Agora não** (dispensa aquela versão) e **Atualizar**. Nada é baixado ou instalado sem confirmação; o arquivo é verificado por SHA-256 contra a release oficial.
- **AppImage** em execução é substituído de forma atômica; `.deb`/`.rpm` abrem o instalador do sistema; `.sh` é salvo em `Downloads`.
- **Ícone na dock do GNOME corrigido** com o app id `com.camcore.client` compartilhado entre a janela GTK4, o atalho `.desktop` e os ícones.
- **Versão V1.16**: cliente/servidor Rust (`1.16.0`) e servidor Android (`versionCode 16`) atualizados, mantendo o protocolo Camcore v2, a migração automática de configurações da V1.15/V1.14/V1.13 e a proteção contra superaquecimento no Android.

## Instaladores (V1.16)

Os arquivos prontos estão em `dist/V1.16/`:

### Cliente Linux (`dist/V1.16/client/`)
- `camcore_client_V1.16.deb` — Ubuntu/Debian
- `camcore_client_V1.16.rpm` — Fedora/openSUSE
- `camcore_client_V1.16.AppImage` — qualquer distro
- `camcore_client_V1.16.sh` — instalador standalone autocontido
- `camcore_client_V1.16_src.tar.gz` — código-fonte Rust completo
- `INSTALACAO-V1.16.md` e `SHA256SUMS`

### Servidor (`dist/V1.16/server/`)
- `Camcore_server_V1.16.apk` — Camcore Server para Android 7.0+ (API 24)
- `camcore_server_V1.16.deb` — servidor Linux (Rust) para Ubuntu/Debian
- `camcore_server_V1.16.rpm` — servidor Linux (Rust) para Fedora/openSUSE
- `camcore_server_V1.16.sh` — instalador standalone do servidor Linux
- `camcore_server_V1.16` — binário avulso do servidor
- `camcore_server_V1.16_src.tar.gz` — código-fonte Rust completo
- `INSTALACAO-V1.16.md` e `SHA256SUMS`

Instruções detalhadas: `dist/V1.16/client/INSTALACAO-V1.16.md` e
`dist/V1.16/server/INSTALACAO-V1.16.md`. Notas de build e validação:
`BUILD-PROCESS-V1.16.md`. Histórico de novidades: `CHANGELOG.md`. Próximas
atualizações planejadas: `PLANO-V1.16.md`.

## Compilação (OpenCode / Terminal)

### 1. Cliente e servidor Linux (Rust)
```bash
source ~/.local/bin/livecore-build-env   # sysroot GTK4 no ambiente de build
export PATH="$HOME/.cargo/bin:$PATH"
cd rust
cargo build --release -p camcore-client -p camcore-server
```

Binários gerados em `rust/target/release/` (`camcore-client` e `camcore-server`).
Para empacotar `.deb`, `.rpm`, `.AppImage`, `.sh`, ícones e checksums:
```bash
tools/package-v1.16.sh
```

### 2. Servidor Android (.apk)
```bash
cd android-server
./gradlew assembleRelease --offline
```
Gera `android-server/app/build/outputs/apk/release/app-release.apk`
(cópia de distribuição em `dist/V1.16/server/Camcore_server_V1.16.apk`).

### 3. Cliente Android (.apk)
```bash
cd android-client
./gradlew assembleRelease --offline
```
Gera `android-client/app/build/outputs/apk/release/app-release.apk`
(cópia de distribuição em `dist/android-client/Camcore-Client-V1.13.apk`).

## Solução de problemas

Se o aplicativo não abrir após instalar, veja as seções de solução de problemas em
`dist/V1.16/client/INSTALACAO-V1.16.md` e `dist/V1.16/server/INSTALACAO-V1.16.md`.
A V1.16 mantém os nomes novos de pacote, atalho e ícone e remove resíduos das
versões anteriores durante a instalação.
