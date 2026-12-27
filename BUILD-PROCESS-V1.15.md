# Camcore Suite V1.15 — processo de build e validação

Data: 2026-12-26

## O que mudou em relação à V1.14

### Proteção contra superaquecimento no servidor Android
- `android-server/app/src/main/java/com/camcore/suite/MainActivity.kt`:
  - novo controle de blackout com estado próprio (`blackoutActive`) e
    `applyBlackoutState()`;
  - ao apagar a tela, define brilho mínimo de hardware (`0.01f`), remove
    `FLAG_KEEP_SCREEN_ON` para o Android desligar o painel de verdade e mantém
    a captura/rede ativas pelo `WakeLock` parcial do serviço em primeiro plano;
  - oculta o `TextureView` de preview e pausa a renderização nativa;
  - ao acender, restaura brilho do sistema, visibilidade do preview e
    `FLAG_KEEP_SCREEN_ON`.
- `android-server/app/src/main/java/com/camcore/suite/NativeCapture.kt`:
  - novo `previewEnabled`/`setPreviewEnabled()`; o passe de renderização do
    preview é ignorado durante o blackout, mantendo o stream H.264 ativo.
- `android-server/app/src/main/assets/index.html`:
  - nova opção **Apagar tela sozinho** em Configurações: Desligado, 30 s,
    1 min (padrão), 2 min e 5 min;
  - preferência persistida em `localStorage` (`camcore_auto_blackout_s`);
  - timer reiniciado por toque/tecla e pausado quando a página não está
    visível; blackout manual e automático compartilham o mesmo estado.

### Versões e empacotamento
- `android-server`: `versionCode=15`, `versionName="1.15"`, `server_hello`
  reporta `version: "1.15"`; APK assinado com a mesma chave de release
  (`com.camcore.suite`).
- `rust/`: crates `camcore-client` e `camcore-server` em `1.15.0`; rótulos,
  `APP_NAME`/`APP_VERSION` e documentação atualizados para V1.15. O cliente
  migra automaticamente configurações salvas de `camcore-client-v1.14` e
  `Camcore Client V1.13`.
- `tools/package-v1.15.sh`: gera `dist/V1.15/client` e `dist/V1.15/server`
  (`.deb`, `.rpm`, `.AppImage`, instaladores `.sh`, binário avulso, APK,
  fontes, documentação e `SHA256SUMS`), limpando instalações V1.14 e anteriores.
- `tools/release.sh`: versão padrão atualizada para `v1.15`.
- `README.md`, `rust/README.md` e documentação gerada em `dist/V1.15/`
  atualizados com as novidades e versões da V1.15.

## Comandos de build

### Cliente e servidor Linux (Rust)
```bash
source ~/.local/bin/livecore-build-env
export PATH="$HOME/.cargo/bin:$PATH"
cd rust
cargo build --release -p camcore-client -p camcore-server --offline
```

Saídas em `rust/target/release/camcore-client` e `rust/target/release/camcore-server`.

### Servidor Android (release assinado)
```bash
cd android-server
./gradlew assembleRelease --offline
```

- `applicationId`: `com.camcore.suite`
- `versionCode=15`, `versionName="1.15"`
- Saída: `android-server/app/build/outputs/apk/release/app-release.apk`
  (copiada para `dist/V1.15/server/Camcore_server_V1.15.apk` pelo empacotador).

### Empacotamento
```bash
tools/package-v1.15.sh
```

## Distribuição

- `dist/V1.15/client/`: `camcore_client_V1.15.{deb,rpm,AppImage,sh,png,svg}`,
  `camcore_client_V1.15_src.tar.gz`, `INSTALACAO-V1.15.md`, `SHA256SUMS`.
- `dist/V1.15/server/`: `Camcore_server_V1.15.apk`,
  `camcore_server_V1.15.{deb,rpm,sh}` (e binário avulso
  `camcore_server_V1.15`), `camcore_server_V1.15_src.tar.gz`,
  `camcore-server.service`, `camcore-server.default`, `INSTALACAO-V1.15.md`,
  `SHA256SUMS`.

## Validação executada (2026-12-26)

- `cargo build --release -p camcore-client -p camcore-server --offline`:
  concluído com sucesso (`camcore-client` e `camcore-server` `1.15.0`).
- `./gradlew assembleRelease --offline`: `BUILD SUCCESSFUL`.
- APK verificado com `apksigner verify --print-certs`: assinatura válida,
  certificado SHA-256
  `11dd2399336a8d9d344213edfb6c5f83ef8eddca43c2d050987994adf0d7f0cf`
  (mesma chave da V1.13/V1.14).
- `aapt dump badging`: `package: name='com.camcore.suite' versionCode='15'
  versionName='1.15'`.
- Conteúdo do APK conferido: `assets/index.html` contém a opção
  **Apagar tela sozinho** (`setAutoBlackout`) e os rótulos V1.15.
- `dpkg-deb -f`: `Package: camcore-client`, `Version: 1.15.0` e
  `Package: camcore-server`, `Version: 1.15.0`.
- `sha256sum -c SHA256SUMS`: OK em `dist/V1.15/client/` e
  `dist/V1.15/server/`.
- Binários extraídos dos `.deb` têm SHA-256 idêntico aos binários compilados em
  `rust/target/release/` e ao binário avulso do servidor.
- `bash -n` validado em `tools/package-v1.15.sh` e `tools/release.sh`.
- `rust/target/` e artefatos binários grandes de `dist/` não são versionados;
  os arquivos finais são publicados como assets da GitHub Release `v1.15`.
