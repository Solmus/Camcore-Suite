# Camcore Client V1.13 — instaladores

Gerado em 2026-12-20. Pacote renomeado para **`camcore-client`**, com nomes de
arquivos `camcore_client_V1.13` para evitar colisão com as instalações antigas
(`camcore-suite` / `camcore-linux-client`) que deixavam resíduos no menu.

## Arquivos desta pasta

| Arquivo | Uso |
|---|---|
| `camcore_client_V1.13.deb` | Ubuntu, Debian, Linux Mint, Pop!_OS, Zorin |
| `camcore_client_V1.13.rpm` | Fedora, openSUSE, RHEL, Rocky, AlmaLinux |
| `camcore_client_V1.13.AppImage` | Qualquer distro (executa sem instalar) |
| `camcore_client_V1.13.sh` | Instalador standalone (não precisa de .deb/.rpm/FUSE/internet) |
| `camcore_client_V1.13.png` / `.svg` | Ícone/logo do aplicativo |
| `SHA256SUMS` | Conferência de integridade |

O `.sh` já contém o AppImage embutido. Ele instala em
`/opt/Camcore Client V1.13`, cria o atalho do menu, instala o ícone em todos os
tamanhos, cria o comando `camcore-client` e limpa resíduos das versões antigas.

## Instalação recomendada

### Ubuntu / Debian (.deb)
```bash
sudo apt install ./camcore_client_V1.13.deb
```

### Fedora / openSUSE (.rpm)
```bash
sudo dnf install ./camcore_client_V1.13.rpm
# openSUSE: sudo zypper install ./camcore_client_V1.13.rpm
```

### Instalador standalone (.sh)
```bash
bash camcore_client_V1.13.sh
# ou
chmod +x camcore_client_V1.13.sh
./camcore_client_V1.13.sh
```
O instalador pede a senha do `sudo` automaticamente. Para desinstalar:
```bash
sudo bash camcore_client_V1.13.sh --uninstall
```

### AppImage (sem instalar)
```bash
chmod +x camcore_client_V1.13.AppImage
./camcore_client_V1.13.AppImage
```

## Abrir pelo menu

Depois de instalar, pesquise no menu por:

- `Camcore`
- `Camcore Client`
- `webcam`

O atalho usa:

```ini
Name=Camcore Client V1.13
Exec="/opt/Camcore Client V1.13/camcore-client" --no-sandbox --ozone-platform-hint=auto %U
Icon=camcore-client
StartupWMClass=camcore-client
NoDisplay=false
Terminal=false
```

O `--no-sandbox` é intencional: evita a falha de abertura causada pelo sandbox
do Chromium em sistemas nos quais o `chrome-sandbox` perdeu o setuid ou o
AppArmor bloqueia namespaces de usuário.

## Se o aplicativo não abrir

1. Teste pelo terminal (mostra a mensagem real de erro):
   ```bash
   camcore-client
   # ou
   "/opt/Camcore Client V1.13/camcore-client" --no-sandbox --ozone-platform-hint=auto
   ```
2. Confira o atalho:
   ```bash
   grep -E '^(Name|Exec|Icon|StartupWMClass|NoDisplay|Terminal)=' /usr/share/applications/camcore-client.desktop
   ```
3. Atualize os caches do menu/ícones:
   ```bash
   sudo update-desktop-database /usr/share/applications
   sudo gtk-update-icon-cache -f -t /usr/share/icons/hicolor
   ```
4. Faça logoff/login da sessão gráfica (o GNOME só recarrega alguns menus
   nesse momento).
5. Remova restos de versões antigas, se ainda existirem:
   ```bash
   sudo apt remove --purge camcore-suite camcore-linux-client
   sudo rm -rf "/opt/Camcore Suite V1.0.9" \
               /usr/share/applications/camcore-suite.desktop \
               /usr/local/bin/camcore-suite
   ```

## Câmera virtual

O pós-instalação configura o `v4l2loopback` em `/dev/video10` e adiciona os
usuários ao grupo `video`. Se o módulo não estiver instalado:

```bash
sudo apt install v4l2loopback-dkms v4l2loopback-utils
sudo modprobe v4l2loopback video_nr=10 card_label="Camcore Virtual Cam" exclusive_caps=1
```

Depois selecione **Camcore Camera** no OBS, Google Meet, Zoom ou Discord.


## Novidades da V1.13

- **Pareamento automático ao abrir o cliente:** o Camcore Client identifica e
  conecta sozinho a um servidor disponível via USB (ADB) ou Wi-Fi, mesmo que
  exista um último destino salvo de outra rede/celular. O USB tem prioridade
  quando o cabo está conectado, e a descoberta Wi-Fi assume quando o servidor
  responde.
- **Sincronização de resolução e FPS nos dois sentidos:** o servidor Android
  reconhece a resolução e o FPS efetivamente suportados pela câmera do
  smartphone e envia esses valores no status. O cliente atualiza automaticamente
  os seletores do PC (e o cliente Android) para refletir o estado real do
  celular; ao alterar no PC, o comando é aplicado no servidor e o estado real
  volta para o cliente.
- **Servidor Android V1.13:** captura nativa em Kotlin (Camera2 -> EGL/OpenGL ->
  MediaCodec H.264) com áudio PCM contínuo, envio do status efetivo de
  resolução/FPS e identificação `server_hello` ao parear. Continua transmitindo
  com tela apagada/bloqueada, em segundo plano e split screen.
- **Cliente Linux V1.13:** recebe H.264 (binário tipo 3), mantém o formato da
  câmera virtual v4l2loopback fixo durante trocas de resolução do celular e
  aplica no próprio painel a resolução/FPS enviados pelo smartphone.
- **Cliente Android V1.13:** pareamento automático sem ficar preso ao último
  destino salvo e sincronização dos controles de resolução/FPS com o servidor.
- Os clientes continuam aceitando servidores antigos (MJPEG) e o servidor novo
  requer o cliente V1.13 para H.264 (o cliente V1.13 aceita ambos).

## Integridade

Confira com:
```bash
sha256sum -c SHA256SUMS
```
