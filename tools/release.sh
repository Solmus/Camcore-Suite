#!/usr/bin/env bash
#
# Camcore Suite - publica a release no GitHub (tag + assets).
#
# Uso:
#   tools/release.sh              # publica a versao padrao (v1.12)
#   tools/release.sh v1.12        # publica a versao indicada
#   tools/release.sh --force      # permite mover tag/historico divergente
#   tools/release.sh --help
#
# O que faz:
#   1. Confere pre-requisitos (git, gh autenticado, remote origin)
#   2. Valida os SHA256SUMS dos instaladores e do APK
#   3. Verifica a assinatura do APK (se o apksigner estiver disponivel)
#   4. Garante que a tag existe e nao aponta para outro commit no remoto
#   5. Envia a branch atual e a tag
#   6. Cria (ou atualiza) a GitHub Release com os binarios anexados
#
# Requisitos: git, gh (GitHub CLI) autenticado, e os arquivos em dist/.
#
set -Eeuo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

VERSION="v1.12"
FORCE=0

log()  { printf '\033[1;36m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33m[!]\033[0m %s\n' "$*"; }
err()  { printf '\033[1;31m[x]\033[0m %s\n' "$*" >&2; }
die()  { err "$*"; exit 1; }

usage() {
    sed -n '2,22p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
    exit 0
}

for arg in "$@"; do
    case "$arg" in
        -h|--help) usage ;;
        --force)   FORCE=1 ;;
        v*)        VERSION="$arg" ;;
        *)         VERSION="v$arg" ;;
    esac
done

VER="${VERSION#v}"                       # ex.: 1.12
FILE_PREFIX="camcore_client_V${VER}"     # ex.: camcore_client_V1.12
DIST_LINUX="dist/V${VER}"
DIST_ANDROID="dist/android"
DIST_ANDROID_CLIENT="dist/android-client"

# ---------------------------------------------------------------------------
# Pre-requisitos
# ---------------------------------------------------------------------------
log "Verificando pre-requisitos..."
command -v git >/dev/null 2>&1 || die "git nao encontrado."
command -v gh  >/dev/null 2>&1 || die "GitHub CLI (gh) nao encontrado. Instale com: sudo apt install gh"
git rev-parse --is-inside-work-tree >/dev/null 2>&1 || die "Este diretorio nao e um repositorio git."
git remote get-url origin >/dev/null 2>&1 || die "Remote 'origin' nao configurado."

if ! gh auth status >/dev/null 2>&1; then
    err "Voce nao esta autenticado no GitHub."
    printf '    Rode primeiro: gh auth login\n'
    exit 1
fi

# ---------------------------------------------------------------------------
# Seguranca: nenhuma keystore/senha pode estar rastreada
# ---------------------------------------------------------------------------
if git ls-files | grep -qiE '(\.jks$|\.keystore$|(^|/)keystore\.properties$)'; then
    die "Ha arquivos de assinatura rastreados pelo Git. Remova-os do indice antes de publicar."
fi

# ---------------------------------------------------------------------------
# Arquivos e integridade
# ---------------------------------------------------------------------------
NOTES="$DIST_LINUX/INSTALACAO-V${VER}.md"
if [ -f "$DIST_ANDROID/Camcore_server_V${VER}.apk" ]; then
    APK_PATH="$DIST_ANDROID/Camcore_server_V${VER}.apk"
else
    APK_PATH="$DIST_ANDROID/Camcore-Suite-V${VER}.apk"
fi
APK_NAME="$(basename "$APK_PATH")"
CLIENT_APK_PATH="$DIST_ANDROID_CLIENT/Camcore-Client-V${VER}.apk"
if [ -f "$DIST_LINUX/${FILE_PREFIX}.AppImage" ]; then
    APPIMAGE_PATH="$DIST_LINUX/${FILE_PREFIX}.AppImage"
else
    APPIMAGE_PATH="$DIST_LINUX/${FILE_PREFIX}.appimage"
fi
ASSETS=(
    "$DIST_LINUX/${FILE_PREFIX}.deb"
    "$DIST_LINUX/${FILE_PREFIX}.rpm"
    "$APPIMAGE_PATH"
    "$DIST_LINUX/${FILE_PREFIX}.sh"
    "$APK_PATH"
    "$CLIENT_APK_PATH"
)

[ -f "$NOTES" ] || die "Notas da release nao encontradas: $NOTES"
for f in "${ASSETS[@]}"; do
    [ -f "$f" ] || die "Asset ausente: $f"
done

log "Conferindo checksums dos instaladores..."
( cd "$DIST_LINUX" && sha256sum -c SHA256SUMS )

log "Conferindo checksum do APK..."
( cd "$DIST_ANDROID" && sha256sum -c SHA256SUMS )

log "Conferindo checksum do APK cliente..."
( cd "$DIST_ANDROID_CLIENT" && sha256sum -c SHA256SUMS )

SDK="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-$HOME/Android/Sdk}}"
APKSIGNER="$(ls "$SDK"/build-tools/*/apksigner 2>/dev/null | sort -V | tail -1 || true)"
if [ -n "${APKSIGNER:-}" ]; then
    log "Verificando assinatura do APK..."
    "$APKSIGNER" verify "$APK_PATH" >/dev/null 2>&1 \
        || die "APK sem assinatura valida: $APK_PATH"
    "$APKSIGNER" verify "$CLIENT_APK_PATH" >/dev/null 2>&1 \
        || die "APK cliente sem assinatura valida: $CLIENT_APK_PATH"
else
    warn "apksigner nao encontrado (SDK: $SDK); pulando verificacao de assinatura."
fi

# ---------------------------------------------------------------------------
# Tag
# ---------------------------------------------------------------------------
git rev-parse -q --verify "refs/tags/$VERSION" >/dev/null 2>&1 \
    || die "A tag $VERSION nao existe. Crie antes: git tag -a $VERSION -m \"Camcore Suite $VERSION\""

LOCAL_TAG_SHA="$(git rev-parse "$VERSION^{}")"
REMOTE_TAG_SHA="$(git ls-remote --tags origin "refs/tags/$VERSION^{}" | awk '{print $1}')"
TAG_NEEDS_FORCE=0
if [ -n "$REMOTE_TAG_SHA" ] && [ "$REMOTE_TAG_SHA" != "$LOCAL_TAG_SHA" ]; then
    if [ "$FORCE" -eq 1 ]; then
        warn "A tag $VERSION difere no remoto e sera forcada (--force)."
        TAG_NEEDS_FORCE=1
    else
        die "A tag $VERSION ja existe no remoto apontando para outro commit.
    Se for intencional, rode com --force (movera a tag)."
    fi
fi

# ---------------------------------------------------------------------------
# Estado do repositorio
# ---------------------------------------------------------------------------
BRANCH="$(git branch --show-current)"
[ -n "$BRANCH" ] || die "Nao foi possivel detectar o branch atual (HEAD destacado?)."

if [ -n "$(git status --porcelain)" ]; then
    warn "Existem alteracoes nao commitadas:"
    git status --short
    if [ -t 0 ]; then
        read -r -p "Continuar mesmo assim? [s/N] " ans
        [[ "$ans" =~ ^[sSyY]$ ]] || die "Cancelado."
    else
        die "Commit/push cancelado: working tree sujo e sessao nao interativa."
    fi
fi

# ---------------------------------------------------------------------------
# Push
# ---------------------------------------------------------------------------
git fetch -q origin || true
BRANCH_NEEDS_FORCE=0
if git rev-parse -q --verify "refs/remotes/origin/$BRANCH" >/dev/null 2>&1; then
    if ! git merge-base --is-ancestor "origin/$BRANCH" HEAD; then
        if [ "$FORCE" -eq 1 ]; then
            warn "Historico local divergiu de origin/$BRANCH; usando --force-with-lease."
            BRANCH_NEEDS_FORCE=1
        else
            die "Historico local divergiu de origin/$BRANCH.
    Se for intencional (ex.: commit amendado), rode com --force."
        fi
    fi
fi

log "Enviando branch $BRANCH para origin..."
if [ "$BRANCH_NEEDS_FORCE" -eq 1 ]; then
    git push --force-with-lease -u origin "$BRANCH"
else
    git push -u origin "$BRANCH"
fi

log "Enviando tag $VERSION..."
if [ "$TAG_NEEDS_FORCE" -eq 1 ]; then
    git push -f origin "$VERSION"
else
    git push origin "$VERSION"
fi

# ---------------------------------------------------------------------------
# GitHub Release
# ---------------------------------------------------------------------------
if gh release view "$VERSION" >/dev/null 2>&1; then
    warn "Release $VERSION ja existe; atualizando assets (--clobber)..."
    gh release upload "$VERSION" "${ASSETS[@]}" --clobber
else
    log "Criando release $VERSION..."
    gh release create "$VERSION" \
        --verify-tag \
        --title "Camcore Suite V${VER}" \
        --notes-file "$NOTES" \
        "${ASSETS[@]}"
fi

RELEASE_URL="$(gh release view "$VERSION" --json url -q .url 2>/dev/null || true)"
log "Release publicada com sucesso!"
[ -n "$RELEASE_URL" ] && printf '    %s\n' "$RELEASE_URL"
