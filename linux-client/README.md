# Camcore Client V1.12 — Guia de Uso e Compilação

## Visão Geral
O **Camcore Suite** transforma seu smartphone Android em uma webcam e microfone de baixa latência para Linux (OBS Studio, Google Meet, Zoom, Discord), operando via **USB (ADB)** ou **Wi-Fi (Rede Local)**.

## Como Usar
1. **No Android:** Abra o **Camcore Server** (mantenha na tela ou use o botão de lua no topo para apagar a tela e poupar bateria).
2. **No Linux:** Abra o **Camcore Client V1.12**. Ele detecta automaticamente o celular conectado via USB ou na mesma rede Wi-Fi.
3. **OBS / Chamadas:** Clique na engrenagem e ative a **Câmera Virtual** (`/dev/video10`). Selecione **Camcore Camera** no seu software de vídeo.

## Atalhos e Controles
- **Toque na tela:** Oculta ou exibe toda a HUD.
- **AF (ao lado do microfone):** Aciona o foco automático contínuo na câmera do smartphone.
- **Auto Rotação:** Detecta automaticamente a orientação vertical ou horizontal do smartphone.
- **Encerrar (botão vermelho no final):** Exibe confirmação e encerra ambos os aplicativos (Linux e Android) sem reconexão automática.

## Compilação (OpenCode / Terminal)
### 1. Cliente Linux (.deb, .rpm e .AppImage)
```bash
cd linux-client
npm install
npm run build:linux
```

Saídas em `linux-client/dist/`:
- `camcore_client_V1.12.deb`
- `camcore_client_V1.12.rpm`
- `camcore_client_V1.12.AppImage`

### 2. Instalador standalone (.sh)
```bash
cp build/installer.sh.in dist/camcore_client_V1.12.sh
cat dist/camcore_client_V1.12.AppImage >> dist/camcore_client_V1.12.sh
chmod 755 dist/camcore_client_V1.12.sh
```

### 3. Servidor Android (.apk)
```bash
cd ../android-server
gradle assembleDebug
```

## Observação sobre o RPM
Para gerar o RPM, o `rpmbuild` precisa estar disponível. Veja
`../BUILD-PROCESS-V1.12.md` para o procedimento usado neste projeto.
