# Camcore Server V1.16 — servidor Linux (Rust) e servidor Android (APK)

Esta pasta contém o servidor nativo em Rust para Linux e o aplicativo
**Camcore Server** para Android (APK), ambos compatíveis com o protocolo
Camcore v2 e com o Camcore Client V1.16 (e anteriores).

## Arquivos desta pasta

| Arquivo | Uso |
|---|---|
| `Camcore_server_V1.16.apk` | Aplicativo **Camcore Server** para Android 7.0+ (API 24), assinado |
| `camcore_server_V1.16.deb` | Ubuntu/Debian (instala binário + serviço systemd) |
| `camcore_server_V1.16.rpm` | Fedora/openSUSE/RHEL (instala binário + serviço systemd) |
| `camcore_server_V1.16.sh` | Instalador standalone (binário embutido, sem FUSE/rede) |
| `camcore_server_V1.16` | Binário avulso (executar direto, sem instalar) |
| `camcore-server.service` | Unidade systemd de referência |
| `camcore-server.default` | Exemplo de configuração `/etc/default/camcore-server` |
| `camcore_server_V1.16_src.tar.gz` | Código-fonte Rust completo |
| `SHA256SUMS` | Conferência de integridade |

## O que o servidor faz

- Escuta WebSocket em `ws://0.0.0.0:8765` (protocolo Camcore v2).
- Responde descoberta UDP na porta `8766` (`discover` -> `offer`).
- Captura vídeo de `/dev/video0` (se existir) ou gera `testsrc2`, codifica em
  H.264 Annex-B (baseline, sem B-frames, keyframe ~1 s) e envia frames binários
  tipo 3.
- Gera/transporta áudio PCM mono 48 kHz (tipo 2). Por padrão envia silêncio;
  configure `CAMCORE_AUDIO_INPUT=pulse` ou `alsa` para o microfone real.
- Aceita os controles do cliente: `resolution`, `fps`, `switch_camera`,
  `toggle_video`, `toggle_audio`, `auto_rotate`, `flip_h`, `flip_v`,
  `fit`, `autofocus`, além de `shutdown_session`.
- Requer `ffmpeg` com `libx264` em tempo de execução.

## Servidor Android (APK)

`Camcore_server_V1.16.apk` transforma o próprio smartphone Android em câmera
e microfone para o cliente Linux, com captura nativa Camera2/MediaCodec
(H.264 sem B-frames) e envio contínuo em segundo plano.

- Pacote: `com.camcore.suite`
- Versão: `1.16` (`versionCode 16`)
- Requisitos: Android 7.0+ (API 24)
- Assinatura: mesma chave da V1.13 (atualiza por cima mantendo os dados)
- Captura de áudio em blocos de 20 ms com `VOICE_RECOGNITION` (fallback
  `MIC`), mantendo microfone e vídeo locais sincronizados e reduzindo a
  latência até o cliente Linux
- **Proteção contra superaquecimento**: apagamento automático da tela após
  inatividade (Desligado, 30 s, 1 min, 2 min ou 5 min; padrão 1 min), com
  liberação do timeout do painel, preview oculto e renderização pausada sem
  interromper a transmissão

Instalação por USB (ADB):
```bash
adb install -r Camcore_server_V1.16.apk
```
Ou copie o APK para o celular e abra-o permitindo a instalação de fontes
desconhecidas. Depois abra **Camcore Server** no celular e o **Camcore Client**
no Linux; o pareamento ocorre por USB (ADB) ou Wi-Fi na mesma rede.

## Instalação do servidor Linux

### Ubuntu / Debian
```bash
sudo apt install ./camcore_server_V1.16.deb
sudo systemctl status camcore-server
```

### Fedora / openSUSE
```bash
sudo dnf install ./camcore_server_V1.16.rpm
sudo systemctl status camcore-server
```

### Instalador standalone
```bash
sudo bash camcore_server_V1.16.sh
# desinstalar: sudo bash camcore_server_V1.16.sh --uninstall
```

### Binário avulso
```bash
chmod +x camcore_server_V1.16
./camcore_server_V1.16
```

## Configuração (`/etc/default/camcore-server`)

| Variável | Padrão | Descrição |
|---|---|---|
| `CAMCORE_DEVICE_NAME` | hostname | Nome na descoberta e no status |
| `CAMCORE_WS_PORT` | `8765` | Porta WebSocket |
| `CAMCORE_DISCOVERY_PORT` | `8766` | Porta UDP de descoberta |
| `CAMCORE_VIDEO_DEVICE` | `/dev/video0` ou `test` | Dispositivo V4L2 ou `test` (`testsrc2`) |
| `CAMCORE_AUDIO_INPUT` | `silence` | `silence`, `pulse`, `alsa` ou `lavfi:...` |

Após alterar: `sudo systemctl restart camcore-server`.

## Teste rápido

No cliente V1.16, o servidor aparece automaticamente na descoberta (mesma rede
local) ou pode ser conectado por IP (`ws://IP:8765`). Em uma máquina só, use
`IP 127.0.0.1`.

## Integridade

```bash
sha256sum -c SHA256SUMS
```
