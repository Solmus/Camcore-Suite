# Camcore Suite V1.16 — plano de atualização com popup de changelog

Data: 2026-12-26

## Objetivo

Permitir que os aplicativos Camcore avisem quando houver uma release nova no
GitHub, mostrando uma popup com as novidades da versão e deixando o usuário
confirmar se deseja atualizar. **Não haverá atualização silenciosa/automática**:
o download e a instalação só começam após o clique em **Atualizar**.

## Fluxo planejado

1. **Detectar versão disponível**
   - Consultar `https://api.github.com/repos/Solmus/Camcore-Suite/releases/latest`.
   - Comparar `tag_name` (ex.: `v1.16`) com a versão local do app.
   - Fazer a verificação ao abrir o app e, no máximo, uma vez a cada 24 h;
     falhas de rede/offline são ignoradas sem atrapalhar o uso normal.
   - Guardar a última versão dispensada pelo usuário para não repetir a popup
     a cada abertura.

2. **Popup de novidades**
   - Exibir:
     - versão instalada e versão disponível;
     - lista curta de novidades da release (changelog);
     - botões **Agora não** e **Atualizar**.
   - Opcional em Configurações: botão **Procurar atualização** e chave
     **Avisar sobre novas versões**.

3. **Download e verificação**
   - Ao clicar em **Atualizar**, selecionar o asset conforme app/plataforma:
     - Android Server: `Camcore_server_V<versao>.apk`
     - Cliente Linux: `camcore_client_V<versao>.AppImage`, `.deb`, `.rpm` ou `.sh`
     - Servidor Linux: `camcore_server_V<versao>` ou pacote `.deb`/`.rpm`/`.sh`
   - Baixar com indicação de progresso e tratar erro/cancelamento.
   - Conferir o `SHA256SUMS` da release antes de instalar.
   - No Android, adicionalmente validar que o APK é assinado pelo mesmo
     certificado da instalação atual.

4. **Instalação com confirmação do sistema**
   - **Android Server / Android Client:** salvar o APK em cache/arquivos do app,
     expor via `FileProvider` e abrir o instalador do Android
     (`ACTION_VIEW`/`application/vnd.android.package-archive`). O usuário
     confirma a instalação; não usar root/device-owner para instalação
     silenciosa.
   - **Cliente Linux (AppImage):** substituir o AppImage de forma segura
     (download em arquivo temporário + troca atômica) e oferecer reiniciar.
   - **Cliente/Servidor Linux (`.deb`/`.rpm`):** abrir o instalador do sistema
     ou orientar o comando com `pkexec`/terminal; não tentar instalar sem
     permissão do usuário.
   - **Servidor Linux (binário avulso/systemd):** atualizar apenas com confirmação
     e reiniciar o serviço ao final.

5. **Pós-atualização**
   - Exibir confirmação e versão instalada.
   - Manter configurações e dados existentes; cada nova versão deve continuar
     incrementando `versionCode` (Android) e versão dos crates/binários.

## Processo de changelog a partir da V1.16

- Manter `CHANGELOG.md` na raiz (já iniciado com as versões V1.14/V1.15), com
  uma seção por versão contendo apenas mudanças voltadas ao usuário (curtas e
  objetivas).
- A cada nova versão:
  1. adicionar a seção da versão no `CHANGELOG.md`;
  2. usar um recorte dessa seção como corpo/notas da GitHub Release;
  3. embutir o mesmo texto no app (ou obtê-lo das notas da release) para a
     popup de atualização;
  4. atualizar `README.md`, `BUILD-PROCESS-<versao>.md` e scripts de
     empacotamento.
- Separar claramente:
  - **notas de release/changelog:** curtas, para a popup e para a página da
    release;
  - **guia de instalação (`INSTALACAO-*.md`):** detalhado, para quem está
    instalando pela primeira vez.
- Futuramente ajustar `tools/release.sh` para publicar as notas curtas a partir
  do `CHANGELOG.md` em vez de usar o guia de instalação inteiro como descrição
  da release.

## Segurança e compatibilidade

- Usar somente HTTPS e releases oficiais do repositório
  `github.com/Solmus/Camcore-Suite`.
- Verificar checksums e, no Android, a assinatura do APK.
- Nunca instalar sem ação explícita do usuário.
- Manter compatibilidade com o protocolo Camcore v2 e preservar dados/configurações.
- A popup deve funcionar offline (simplesmente não aparece) e não bloquear a
  abertura dos apps.

## Critérios de aceite para implementação

- [ ] App detecta release mais nova sem atrasar a inicialização.
- [ ] Popup mostra versão e changelog curto com **Agora não** e **Atualizar**.
- [ ] “Agora não” dispensa aquela versão sem reinstalar o aviso toda hora.
- [ ] **Atualizar** baixa o asset correto, valida `SHA256SUMS` e abre a
      instalação com confirmação do usuário/sistema.
- [ ] Android atualiza por cima mantendo dados e assinatura.
- [ ] Linux atualiza cliente/servidor sem corromper instalação existente.
- [ ] `CHANGELOG.md` e notas da release passam a ser gerados/atualizados em
      todas as próximas versões.
