# Camcore Suite V1.16 — processo de build e validação

Data: 2026-12-27

## O que mudou em relação à V1.15

### Cliente Linux (Rust + GTK4)
- Novo módulo `rust/client/src/update.rs`: consulta a release mais recente em
  `https://api.github.com/repos/Solmus/Camcore-Suite/releases/latest` via
  `curl`, compara versões, escolhe o instalador adequado e baixa com validação
  SHA-256 contra o `digest` da release.
- Seção **Atualizações** em Configurações: frequência (Diariamente,
  Semanalmente, Mensalmente ou Nunca), aviso de novas versões, procurar agora,
  baixar/instalar e abrir a página de arquivos de instalação no GitHub.
- Popup de nova versão com versão instalada, disponível e novidades da release;
  **Agora não** dispensa aquela versão e **Atualizar** inicia o download.
- Verificação automática ao abrir e a cada 30 min enquanto o app estiver aberto,
  respeitando o intervalo configurado; falhas de rede são ignoradas.
- AppImage em execução é substituído atomicamente; `.deb`/`.rpm` são salvos em
  `Downloads` e abertos no instalador do sistema; `.sh` é salvo em `Downloads`.
- Ícone na dock do GNOME corrigido: `.desktop`, `StartupWMClass` e ícones usam
  `com.camcore.client`, igual ao `app_id` da janela GTK4.
- Configurações agora ficam em `camcore-client-v1.16`, migrando automaticamente
  as da V1.15/V1.14/V1.13.
- Dependência de runtime adicionada: `curl`.

### Versões e empacotamento
- `rust/`: crates `camcore-client` e `camcore-server` em `1.16.0`; cliente e
  servidor atualizados para V1.16.
- `android-server`: `versionCode=16`, `versionName="1.16"`, `server_hello`
  reportando `version: "1.16"`, APK assinado com a mesma chave de release.
- `tools/package-v1.16.sh`: gera `dist/V1.16/client` e `dist/V1.16/server`
  (`.deb`, `.rpm`, `.AppImage`, `.sh`, binário avulso, APK, fontes,
  documentação e `SHA256SUMS`), limpando instalações V1.15 e anteriores.
- `tools/release.sh`: versão padrão atualizada para `v1.16`.

## Comandos de build

### Cliente e servidor Linux (Rust)
```bash
source ~/.local/bin/livecore-build-env
export PATH="$HOME/.cargo/bin:$PATH"
cd rust
cargo build --release -p camcore-client -p camcore-server --offline
cargo test --offline -p camcore-client update::tests
```

### Servidor Android (release assinado)
```bash
cd android-server
./gradlew assembleRelease --offline
```

### Empacotamento
```bash
tools/package-v1.16.sh
```
