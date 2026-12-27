#!/usr/bin/env bash
#
# Gera os entregaveis da Camcore Suite V1.15 (Rust) em dist/V1.15/client e
# dist/V1.15/server: .deb, .rpm, AppImage, instaladores .sh, APK Android do
# Camcore Server, icones, fontes, documentacao e SHA256SUMS.
#
# Uso:
#   tools/package-v1.15.sh
#
# Requer os binarios ja compilados em rust/target/release/:
#   cargo build --release -p camcore-client -p camcore-server
#
set -Eeuo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VER="1.15"
VERSION="1.15.0"
DIST="$ROOT/dist/V${VER}"
BUILD="${CAMCORE_PKG_BUILD:-/tmp/opencode/camcore-v${VER}-build}"
CLIENT_BIN="$ROOT/rust/target/release/camcore-client"
SERVER_BIN="$ROOT/rust/target/release/camcore-server"
ANDROID_SERVER_APK="${CAMCORE_ANDROID_SERVER_APK:-$ROOT/android-server/app/build/outputs/apk/release/app-release.apk}"
ICON_SRC="$ROOT/rust/client/icons/icon.png"
SVG_SRC="$ROOT/rust/client/ui/logo.svg"
APPIMAGE_TOOL="${APPIMAGE_TOOL:-$HOME/.local/share/livecore-build/tools/appimagetool/appimagetool}"

log() { printf '\033[1;36m==>\033[0m %s\n' "$*"; }
die() { printf '\033[1;31m[x]\033[0m %s\n' "$*" >&2; exit 1; }

[ -x "$CLIENT_BIN" ] || die "Binário ausente: $CLIENT_BIN (compilar com cargo build --release -p camcore-client)"
[ -x "$SERVER_BIN" ] || die "Binário ausente: $SERVER_BIN (compilar com cargo build --release -p camcore-server)"
[ -x "$APPIMAGE_TOOL" ] || die "appimagetool não encontrado em $APPIMAGE_TOOL"

rm -rf "$BUILD"
mkdir -p "$BUILD"
rm -rf "$DIST"
mkdir -p "$DIST/client" "$DIST/server"

# ---------------------------------------------------------------------------
# Icones
# ---------------------------------------------------------------------------
gen_icons() {
    local dest="$1"
    python3 - "$ICON_SRC" "$dest" <<'PY'
import sys, os
from PIL import Image
src, dest = sys.argv[1], sys.argv[2]
im = Image.open(src).convert('RGBA')
for size in (16, 24, 32, 48, 64, 128, 256, 512):
    d = os.path.join(dest, 'usr/share/icons/hicolor', f'{size}x{size}', 'apps')
    os.makedirs(d, exist_ok=True)
    out = im.resize((size, size), Image.LANCZOS)
    path = os.path.join(d, 'com.camcore.client.png')
    out.save(path, optimize=True)
    os.chmod(path, 0o644)
os.makedirs(os.path.join(dest, 'usr/share/pixmaps'), exist_ok=True)
pixmap = os.path.join(dest, 'usr/share/pixmaps/com.camcore.client.png')
im.resize((512, 512), Image.LANCZOS).save(pixmap, optimize=True)
os.chmod(pixmap, 0o644)
PY
}

# ---------------------------------------------------------------------------
# Arquivos comuns do cliente
# ---------------------------------------------------------------------------
CLIENT_COMMON="$BUILD/client-common"
mkdir -p "$CLIENT_COMMON"

cat > "$CLIENT_COMMON/com.camcore.client.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Version=1.0
Name=Camcore Client V1.15
GenericName=Webcam Client
Comment=Webcam e microfone do smartphone Android para Linux
Exec="/opt/Camcore Client V1.15/camcore-client" %U
Icon=com.camcore.client
Terminal=false
Categories=AudioVideo;Network;
Keywords=camcore;webcam;camera;video;android;obs;rust;
StartupNotify=true
StartupWMClass=com.camcore.client
NoDisplay=false
EOF
desktop-file-validate "$CLIENT_COMMON/com.camcore.client.desktop"

cat > "$CLIENT_COMMON/postinst" <<'EOF'
#!/bin/sh
# Camcore Client V1.15 - pos-instalacao (.deb/.rpm)
set +e

APP_DIR="/opt/Camcore Client V1.15"
APP_DESKTOP="/usr/share/applications/com.camcore.client.desktop"

# Limpeza de versoes anteriores.
for old_dir in \
    "/opt/Camcore Client V1.14" \
    "/opt/Camcore Client V1.13" \
    "/opt/Camcore Client V1.12" \
    "/opt/Camcore Client V1.10" \
    "/opt/Camcore Suite V1.0.9" \
    "/opt/Camcore Suite V1.0.8" \
    "/opt/Camcore Suite V1.0.6" \
    "/opt/camcore-suite" \
    "/opt/camcore-linux-client"
do
    [ "$old_dir" = "$APP_DIR" ] && continue
    rm -rf "$old_dir" 2>/dev/null
done

rm -f \
    /usr/share/applications/camcore-client.desktop \
    /usr/share/applications/camcore-suite.desktop \
    /usr/share/applications/camcore-linux-client.desktop \
    /usr/share/applications/camcore-suite.desktop.bak \
    /usr/share/pixmaps/camcore-client.png \
    /usr/local/bin/camcore-suite \
    /usr/local/bin/camcore-linux-client 2>/dev/null

for home in /home/*; do
    [ -d "$home" ] || continue
    rm -f \
        "$home/.local/share/applications/camcore-suite.desktop" \
        "$home/.local/share/applications/camcore-linux-client.desktop" \
        "$home/Desktop/camcore-suite.desktop" 2>/dev/null
done

find /usr/share/icons/hicolor -type f \
    \( -name 'camcore-client.png' -o -name 'camcore-suite.png' -o -name 'camcore-linux-client.png' \) \
    -delete 2>/dev/null

if [ -d "$APP_DIR" ]; then
    chmod 755 "$APP_DIR" 2>/dev/null || true
    chmod -R a+rX "$APP_DIR" 2>/dev/null || true
fi
if [ -d /usr/share/icons/hicolor ]; then
    chmod 755 /usr/share/icons/hicolor 2>/dev/null || true
    chmod -R a+rX /usr/share/icons/hicolor 2>/dev/null || true
fi

# Camera virtual (v4l2loopback).
if command -v modprobe >/dev/null 2>&1 && modinfo v4l2loopback >/dev/null 2>&1; then
    if ! lsmod 2>/dev/null | grep -q '^v4l2loopback'; then
        modprobe v4l2loopback video_nr=10 card_label="Camcore Virtual Cam" exclusive_caps=1 2>/dev/null || true
    fi
fi
if [ -d /etc/modules-load.d ]; then
    printf '%s\n' "v4l2loopback" > /etc/modules-load.d/camcore-v4l2loopback.conf
fi
if [ -d /etc/modprobe.d ]; then
    printf '%s\n' 'options v4l2loopback video_nr=10 card_label="Camcore Virtual Cam" exclusive_caps=1' \
        > /etc/modprobe.d/camcore-v4l2loopback.conf
fi
if [ -d /etc/udev/rules.d ]; then
    printf '%s\n' 'KERNEL=="video[0-9]*", SUBSYSTEM=="video4linux", GROUP="video", MODE="0660"' \
        > /etc/udev/rules.d/99-camcore-video.rules
    command -v udevadm >/dev/null 2>&1 && udevadm control --reload-rules 2>/dev/null
    command -v udevadm >/dev/null 2>&1 && udevadm trigger --subsystem-match=video4linux 2>/dev/null
fi
if [ -e /dev/video10 ]; then
    chgrp video /dev/video10 2>/dev/null || true
    chmod 660 /dev/video10 2>/dev/null || true
fi

# Atalho de terminal.
if [ -d /usr/local/bin ]; then
    cat > /usr/local/bin/camcore-client <<WRAPPER
#!/bin/sh
exec "$APP_DIR/camcore-client" "\$@"
WRAPPER
    chmod 755 /usr/local/bin/camcore-client
fi

# Entrada do menu.
if [ -f "$APP_DESKTOP" ]; then
    chmod 644 "$APP_DESKTOP" 2>/dev/null || true
    sed -i 's/^NoDisplay=.*/NoDisplay=false/I' "$APP_DESKTOP" 2>/dev/null || true
    grep -q '^NoDisplay=' "$APP_DESKTOP" || echo 'NoDisplay=false' >> "$APP_DESKTOP"
    grep -q '^StartupNotify=' "$APP_DESKTOP" || echo 'StartupNotify=true' >> "$APP_DESKTOP"
    grep -q '^Terminal=' "$APP_DESKTOP" || echo 'Terminal=false' >> "$APP_DESKTOP"
    grep -q '^StartupWMClass=' "$APP_DESKTOP" || echo 'StartupWMClass=com.camcore.client' >> "$APP_DESKTOP"
    grep -q '^Icon=' "$APP_DESKTOP" || echo 'Icon=com.camcore.client' >> "$APP_DESKTOP"
    grep -q '^Keywords=' "$APP_DESKTOP" || echo 'Keywords=camcore;webcam;camera;video;android;obs;rust;' >> "$APP_DESKTOP"
fi

# Caches de menu/icones.
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t /usr/share/icons/hicolor >/dev/null 2>&1 || true
fi
if command -v kbuildsycoca6 >/dev/null 2>&1; then
    kbuildsycoca6 >/dev/null 2>&1 || true
elif command -v kbuildsycoca5 >/dev/null 2>&1; then
    kbuildsycoca5 >/dev/null 2>&1 || true
fi

# Grupo video para usuarios humanos.
if command -v usermod >/dev/null 2>&1; then
    for home in /home/*; do
        [ -d "$home" ] || continue
        user=$(basename "$home")
        id "$user" >/dev/null 2>&1 || continue
        if ! id -nG "$user" 2>/dev/null | tr ' ' '\n' | grep -qx video; then
            usermod -aG video "$user" 2>/dev/null || true
        fi
    done
fi

echo "Camcore Client V1.15 instalado com sucesso"
exit 0
EOF
chmod 755 "$CLIENT_COMMON/postinst"

cat > "$CLIENT_COMMON/postrm" <<'EOF'
#!/bin/sh
# Camcore Client V1.15 - pos-remocao (.deb/.rpm)
set +e

case "$1" in
    0|remove|purge)
        rm -f /usr/local/bin/camcore-client 2>/dev/null
        rm -f /etc/udev/rules.d/99-camcore-video.rules 2>/dev/null
        rm -f /etc/modules-load.d/camcore-v4l2loopback.conf 2>/dev/null
        rm -f /etc/modprobe.d/camcore-v4l2loopback.conf 2>/dev/null
        if command -v udevadm >/dev/null 2>&1; then
            udevadm control --reload-rules 2>/dev/null
        fi
        if command -v update-desktop-database >/dev/null 2>&1; then
            update-desktop-database /usr/share/applications >/dev/null 2>&1
        fi
        if command -v gtk-update-icon-cache >/dev/null 2>&1; then
            gtk-update-icon-cache -f -t /usr/share/icons/hicolor >/dev/null 2>&1
        fi
        ;;
esac

exit 0
EOF
chmod 755 "$CLIENT_COMMON/postrm"

# ---------------------------------------------------------------------------
# Pacote .deb do cliente
# ---------------------------------------------------------------------------
log "Gerando .deb do cliente..."
CDEB="$BUILD/client-deb"
mkdir -p "$CDEB/DEBIAN" "$CDEB/opt/Camcore Client V1.15"
install -m 755 "$CLIENT_BIN" "$CDEB/opt/Camcore Client V1.15/camcore-client"
install -D -m 644 "$CLIENT_COMMON/com.camcore.client.desktop" "$CDEB/usr/share/applications/com.camcore.client.desktop"
gen_icons "$CDEB"
chmod -R a+rX,go-w "$CDEB"
install -m 755 "$CLIENT_COMMON/postinst" "$CDEB/DEBIAN/postinst"
install -m 755 "$CLIENT_COMMON/postrm" "$CDEB/DEBIAN/postrm"
cat > "$CDEB/DEBIAN/control" <<EOF
Package: camcore-client
Version: $VERSION
Section: video
Priority: optional
Architecture: amd64
Depends: libgtk-4-1, libgdk-pixbuf-2.0-0, libglib2.0-0 | libglib2.0-0t64, xdg-utils
Recommends: ffmpeg, adb, v4l2loopback-dkms, v4l2loopback-utils
Conflicts: camcore-suite, camcore-linux-client
Replaces: camcore-suite, camcore-linux-client
Maintainer: Camcore <camcore@localhost>
Homepage: https://github.com/Solmus/Camcore-Suite
Description: Camcore Client V1.15 (Rust) - webcam e microfone do Android para Linux
 Transforma o smartphone Android em webcam e microfone de baixa latencia
 para Linux, via USB (ADB) ou Wi-Fi, com camera virtual /dev/video10.
EOF
( cd "$CDEB" && find . -path ./DEBIAN -prune -o -type f -print0 | xargs -0 md5sum > DEBIAN/md5sums )
dpkg-deb --build --root-owner-group "$CDEB" "$DIST/client/camcore_client_V${VER}.deb" >/dev/null
cp "$ICON_SRC" "$DIST/client/camcore_client_V${VER}.png"
cp "$SVG_SRC" "$DIST/client/camcore_client_V${VER}.svg"

# ---------------------------------------------------------------------------
# AppVersion AppImage
# ---------------------------------------------------------------------------
log "Gerando AppImage do cliente..."
APPDIR="$BUILD/CamcoreClient.AppDir"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications"
install -m 755 "$CLIENT_BIN" "$APPDIR/camcore-client"
install -m 755 "$CLIENT_BIN" "$APPDIR/usr/bin/camcore-client"
install -m 644 "$CLIENT_COMMON/com.camcore.client.desktop" "$APPDIR/com.camcore.client.desktop"
install -m 644 "$CLIENT_COMMON/com.camcore.client.desktop" "$APPDIR/usr/share/applications/com.camcore.client.desktop"
cp "$ICON_SRC" "$APPDIR/com.camcore.client.png"
cp "$SVG_SRC" "$APPDIR/com.camcore.client.svg"
gen_icons "$APPDIR"
cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/camcore-client" "$@"
EOF
chmod 755 "$APPDIR/AppRun"
chmod -R a+rX "$APPDIR"
ARCH=x86_64 "$APPIMAGE_TOOL" -n --no-check-permissions "$APPDIR" "$DIST/client/camcore_client_V${VER}.AppImage" >/dev/null 2>"$BUILD/appimagetool.err" || {
    cat "$BUILD/appimagetool.err" >&2
    die "falha ao gerar AppImage"
}
chmod 755 "$DIST/client/camcore_client_V${VER}.AppImage"

# ---------------------------------------------------------------------------
# Instalador standalone .sh do cliente (AppImage embutido)
# ---------------------------------------------------------------------------
log "Gerando instalador .sh do cliente..."
CLIENT_SH_TEMPLATE="$BUILD/client-installer.sh.in"
cat > "$CLIENT_SH_TEMPLATE" <<'EOF'
#!/usr/bin/env bash
#
# Camcore Client V1.15 - instalador standalone para Linux (.sh)
#
# Uso:
#   bash camcore_client_V1.15.sh          (instalar)
#   sudo bash camcore_client_V1.15.sh --uninstall
#
set -Eeuo pipefail

APP_NAME="Camcore Client V1.15"
APP_ID="camcore-client"
APP_DESKTOP_ID="com.camcore.client"
APP_ICON="com.camcore.client"
APP_DIR="/opt/Camcore Client V1.15"
DESKTOP_FILE="/usr/share/applications/${APP_DESKTOP_ID}.desktop"
WRAPPER="/usr/local/bin/${APP_ID}"
MARKER="__CAMCORE_PAYLOAD_BELOW__"

log()  { printf '\033[1;36m==>\033[0m %s\n' "$*"; }
err()  { printf '\033[1;31m[x]\033[0m %s\n' "$*" >&2; }

SCRIPT_PATH="$(readlink -f "${BASH_SOURCE[0]:-$0}")"

if [ "${EUID:-$(id -u)}" -ne 0 ]; then
    if command -v sudo >/dev/null 2>&1; then
        log "Solicitando privilegios de administrador (sudo)..."
        exec sudo -E bash "$SCRIPT_PATH" "$@"
    fi
    err "Este instalador precisa ser executado como root."
    err "Use: sudo bash \"$SCRIPT_PATH\""
    exit 1
fi

if [ "${1:-}" = "--uninstall" ]; then
    log "Removendo o ${APP_NAME}..."
    rm -rf "$APP_DIR" 2>/dev/null || true
    rm -f "$DESKTOP_FILE" "/usr/share/applications/${APP_ID}.desktop" "$WRAPPER" 2>/dev/null || true
    find /usr/share/icons/hicolor -type f \( -name "${APP_ICON}.png" -o -name "${APP_ID}.png" \) -delete 2>/dev/null || true
    rm -f "/usr/share/pixmaps/${APP_ICON}.png" "/usr/share/pixmaps/${APP_ID}.png" 2>/dev/null || true
    rm -f /etc/udev/rules.d/99-camcore-video.rules 2>/dev/null || true
    rm -f /etc/modules-load.d/camcore-v4l2loopback.conf 2>/dev/null || true
    rm -f /etc/modprobe.d/camcore-v4l2loopback.conf 2>/dev/null || true
    command -v update-desktop-database >/dev/null 2>&1 && \
        update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 && \
        gtk-update-icon-cache -f -t /usr/share/icons/hicolor >/dev/null 2>&1 || true
    log "Remocao concluida."
    exit 0
fi

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/camcore-install.XXXXXX")"
cleanup() { rm -rf "$TMP_DIR"; }
trap cleanup EXIT

PAYLOAD_LINE="$(awk -v m="$MARKER" '$0 == m { print NR + 1; exit }' "$SCRIPT_PATH" || true)"
if [ -z "${PAYLOAD_LINE:-}" ]; then
    err "Payload nao encontrado neste arquivo."
    exit 1
fi

log "Extraindo o aplicativo (pode levar alguns segundos)..."
tail -n +"$PAYLOAD_LINE" "$SCRIPT_PATH" > "$TMP_DIR/camcore.AppImage"
chmod 755 "$TMP_DIR/camcore.AppImage"
if ! ( cd "$TMP_DIR" && "$TMP_DIR/camcore.AppImage" --appimage-extract >/dev/null 2>&1 ); then
    err "Falha ao extrair o aplicativo embutido."
    err "Alternativa: instale o pacote .deb ou .rpm."
    exit 1
fi
if [ ! -x "$TMP_DIR/squashfs-root/camcore-client" ]; then
    err "Conteudo extraido invalido."
    exit 1
fi

log "Removendo residuos de instalacoes antigas..."
if command -v dpkg >/dev/null 2>&1; then
    for pkg in camcore-suite camcore-linux-client; do
        if dpkg -s "$pkg" >/dev/null 2>&1; then
            DEBIAN_FRONTEND=noninteractive apt-get remove -y "$pkg" >/dev/null 2>&1 || \
                dpkg -r "$pkg" >/dev/null 2>&1 || true
        fi
    done
fi
for old_dir in \
    "/opt/Camcore Client V1.14" \
    "/opt/Camcore Client V1.13" \
    "/opt/Camcore Client V1.12" \
    "/opt/Camcore Client V1.10" \
    "/opt/Camcore Suite V1.0.9" \
    "/opt/Camcore Suite V1.0.8" \
    "/opt/Camcore Suite V1.0.6" \
    "/opt/camcore-suite" \
    "/opt/camcore-linux-client"
do
    [ "$old_dir" = "$APP_DIR" ] && continue
    rm -rf "$old_dir" 2>/dev/null || true
done
rm -f \
    /usr/share/applications/camcore-client.desktop \
    /usr/share/applications/camcore-suite.desktop \
    /usr/share/applications/camcore-linux-client.desktop \
    /usr/share/pixmaps/camcore-client.png \
    /usr/local/bin/camcore-suite \
    /usr/local/bin/camcore-linux-client 2>/dev/null || true
for home in /home/*; do
    [ -d "$home" ] || continue
    rm -f \
        "$home/.local/share/applications/camcore-suite.desktop" \
        "$home/.local/share/applications/camcore-linux-client.desktop" \
        "$home/Desktop/camcore-suite.desktop" 2>/dev/null || true
done
find /usr/share/icons/hicolor -type f \
    \( -name 'camcore-client.png' -o -name 'camcore-suite.png' -o -name 'camcore-linux-client.png' \) \
    -delete 2>/dev/null || true

log "Instalando em $APP_DIR ..."
rm -rf "$APP_DIR"
install -d -m 755 "$(dirname "$APP_DIR")"
cp -a "$TMP_DIR/squashfs-root" "$APP_DIR"
chmod 755 "$APP_DIR"
chmod -R a+rX "$APP_DIR"
chown -R root:root "$APP_DIR"
chmod 755 "$APP_DIR/camcore-client" "$APP_DIR/usr/bin/camcore-client"

if [ -d "$APP_DIR/usr/share/icons/hicolor" ]; then
    install -d -m 755 /usr/share/icons/hicolor
    cp -a "$APP_DIR/usr/share/icons/hicolor/." /usr/share/icons/hicolor/
    chmod 755 /usr/share/icons/hicolor
    chmod -R a+rX /usr/share/icons/hicolor
fi
if [ -f "$APP_DIR/usr/share/icons/hicolor/512x512/apps/${APP_ICON}.png" ]; then
    install -d -m 755 /usr/share/pixmaps
    cp -f "$APP_DIR/usr/share/icons/hicolor/512x512/apps/${APP_ICON}.png" "/usr/share/pixmaps/${APP_ICON}.png"
fi

log "Criando atalho no menu de aplicativos..."
cat > "$DESKTOP_FILE" <<DESKTOP
[Desktop Entry]
Type=Application
Version=1.0
Name=${APP_NAME}
GenericName=Webcam Client
Comment=Webcam e microfone do smartphone Android para Linux
Exec="${APP_DIR}/camcore-client" %U
Icon=${APP_ICON}
Terminal=false
Categories=AudioVideo;Network;
Keywords=camcore;webcam;camera;video;android;obs;rust;
StartupNotify=true
StartupWMClass=${APP_DESKTOP_ID}
NoDisplay=false
DESKTOP
chmod 644 "$DESKTOP_FILE"

cat > "$WRAPPER" <<WRAPPER
#!/bin/sh
exec "${APP_DIR}/camcore-client" "\$@"
WRAPPER
chmod 755 "$WRAPPER"

# Integracao da camera virtual e grupo video.
if command -v modprobe >/dev/null 2>&1 && modinfo v4l2loopback >/dev/null 2>&1; then
    if ! lsmod 2>/dev/null | grep -q '^v4l2loopback'; then
        modprobe v4l2loopback video_nr=10 card_label="Camcore Virtual Cam" exclusive_caps=1 2>/dev/null || true
    fi
fi
[ -d /etc/modules-load.d ] && printf '%s\n' "v4l2loopback" > /etc/modules-load.d/camcore-v4l2loopback.conf
[ -d /etc/modprobe.d ] && printf '%s\n' 'options v4l2loopback video_nr=10 card_label="Camcore Virtual Cam" exclusive_caps=1' \
    > /etc/modprobe.d/camcore-v4l2loopback.conf
if [ -d /etc/udev/rules.d ]; then
    printf '%s\n' 'KERNEL=="video[0-9]*", SUBSYSTEM=="video4linux", GROUP="video", MODE="0660"' \
        > /etc/udev/rules.d/99-camcore-video.rules
    command -v udevadm >/dev/null 2>&1 && udevadm control --reload-rules 2>/dev/null || true
    command -v udevadm >/dev/null 2>&1 && udevadm trigger --subsystem-match=video4linux 2>/dev/null || true
fi
if [ -e /dev/video10 ]; then
    chgrp video /dev/video10 2>/dev/null || true
    chmod 660 /dev/video10 2>/dev/null || true
fi
if command -v usermod >/dev/null 2>&1; then
    for home in /home/*; do
        [ -d "$home" ] || continue
        user=$(basename "$home")
        id "$user" >/dev/null 2>&1 || continue
        if ! id -nG "$user" 2>/dev/null | tr ' ' '\n' | grep -qx video; then
            usermod -aG video "$user" 2>/dev/null || true
        fi
    done
fi
command -v update-desktop-database >/dev/null 2>&1 && \
    update-desktop-database /usr/share/applications >/dev/null 2>&1 || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && \
    gtk-update-icon-cache -f -t /usr/share/icons/hicolor >/dev/null 2>&1 || true

log "${APP_NAME} instalado com sucesso!"
log "Abra pelo menu ou execute: camcore-client"
log "Desinstalar: sudo bash \"$SCRIPT_PATH\" --uninstall"

exit 0
__CAMCORE_PAYLOAD_BELOW__
EOF
cat "$CLIENT_SH_TEMPLATE" "$DIST/client/camcore_client_V${VER}.AppImage" > "$DIST/client/camcore_client_V${VER}.sh"
chmod 755 "$DIST/client/camcore_client_V${VER}.sh"

# ---------------------------------------------------------------------------
# RPM (cliente e servidor) via rpmbuild ou Flatpak Builder
# ---------------------------------------------------------------------------
RPMTOP="$HOME/.cache/camcore-rpm-v${VER}"
rm -rf "$RPMTOP"
mkdir -p "$RPMTOP"/{BUILD,BUILDROOT,RPMS,SOURCES,SPECS,SRPMS,tmp}
rpmbuild_available() {
    if command -v rpmbuild >/dev/null 2>&1; then
        rpmbuild --version >/dev/null 2>&1 && return 0
    fi
    if command -v flatpak >/dev/null 2>&1 && flatpak info org.flatpak.Builder >/dev/null 2>&1; then
        flatpak run --filesystem=host --command=rpmbuild org.flatpak.Builder --version >/dev/null 2>&1 && return 0
    fi
    return 1
}
run_rpmbuild() {
    local spec="$1"
    if command -v rpmbuild >/dev/null 2>&1 && rpmbuild --version >/dev/null 2>&1; then
        rpmbuild -bb --define "_topdir $RPMTOP" --define "_tmppath $RPMTOP/tmp" "$spec"
    elif command -v flatpak >/dev/null 2>&1 && flatpak info org.flatpak.Builder >/dev/null 2>&1; then
        flatpak run --filesystem=host --command=rpmbuild org.flatpak.Builder \
            -bb --define "_topdir $RPMTOP" --define "_tmppath $RPMTOP/tmp" "$spec"
    else
        return 127
    fi
}
rpm_escape_script() {
    # Escapa '%' para scriptlets de spec RPM.
    sed 's/%/%%/g' "$1"
}

if rpmbuild_available; then
    log "Gerando .rpm do cliente..."
    install -m 755 "$CLIENT_BIN" "$RPMTOP/SOURCES/camcore-client"
    install -m 644 "$CLIENT_COMMON/com.camcore.client.desktop" "$RPMTOP/SOURCES/com.camcore.client.desktop"
    install -m 644 "$ICON_SRC" "$RPMTOP/SOURCES/com.camcore.client.png"
    gen_icons "$BUILD/rpm-icons"
    install -m 644 "$BUILD/rpm-icons/usr/share/icons/hicolor/512x512/apps/com.camcore.client.png" "$RPMTOP/SOURCES/icon-512.png"
    CLIENT_SPEC="$RPMTOP/SPECS/camcore-client.spec"
    {
        cat <<EOF
Name: camcore-client
Version: $VERSION
Release: 1
Summary: Camcore Client V1.15 - webcam e microfone do Android para Linux
License: MIT
URL: https://github.com/Solmus/Camcore-Suite
BuildArch: x86_64
AutoReqProv: no
Requires: gtk4, gdk-pixbuf2, glib2, xdg-utils
Recommends: ffmpeg, v4l2loopback
Conflicts: camcore-suite, camcore-linux-client
Obsoletes: camcore-suite < 1.15, camcore-linux-client < 1.15
Source0: camcore-client
Source1: com.camcore.client.desktop
Source2: com.camcore.client.png

%description
Transforma o smartphone Android em webcam e microfone de baixa latencia
para Linux, via USB (ADB) ou Wi-Fi, com camera virtual /dev/video10.

%install
mkdir -p "%{buildroot}/opt/Camcore Client V1.15"
install -m 755 %{_sourcedir}/camcore-client "%{buildroot}/opt/Camcore Client V1.15/camcore-client"
install -d "%{buildroot}/usr/share/applications"
install -m 644 %{_sourcedir}/com.camcore.client.desktop "%{buildroot}/usr/share/applications/com.camcore.client.desktop"
install -d "%{buildroot}/usr/share/icons/hicolor/512x512/apps"
install -m 644 %{_sourcedir}/com.camcore.client.png "%{buildroot}/usr/share/icons/hicolor/512x512/apps/com.camcore.client.png"
install -d "%{buildroot}/usr/share/pixmaps"
install -m 644 %{_sourcedir}/com.camcore.client.png "%{buildroot}/usr/share/pixmaps/com.camcore.client.png"
EOF
        echo '%files'
        echo '"/opt/Camcore Client V1.15/camcore-client"'
        echo '/usr/share/applications/com.camcore.client.desktop'
        echo '/usr/share/icons/hicolor/512x512/apps/com.camcore.client.png'
        echo '/usr/share/pixmaps/com.camcore.client.png'
        echo
        echo '%post'
        rpm_escape_script "$CLIENT_COMMON/postinst"
        echo
        echo '%postun'
        rpm_escape_script "$CLIENT_COMMON/postrm"
    } > "$CLIENT_SPEC"
    if run_rpmbuild "$CLIENT_SPEC" >/dev/null; then
        cp "$RPMTOP/RPMS/x86_64/camcore-client-${VERSION}-1.x86_64.rpm" "$DIST/client/camcore_client_V${VER}.rpm"
    else
        log "AVISO: falha ao gerar .rpm do cliente; continuando sem ele."
    fi
else
    log "AVISO: rpmbuild indisponível; .rpm do cliente não será gerado."
fi

# ---------------------------------------------------------------------------
# Servidor: arquivos comuns
# ---------------------------------------------------------------------------
SERVER_COMMON="$BUILD/server-common"
mkdir -p "$SERVER_COMMON"

cat > "$SERVER_COMMON/camcore-server.service" <<'EOF'
[Unit]
Description=Camcore Server V1.15 (WebSocket + Discovery)
After=network-online.target sound.target
Wants=network-online.target

[Service]
Type=simple
EnvironmentFile=-/etc/default/camcore-server
ExecStart=/usr/bin/camcore-server
Restart=on-failure
RestartSec=2
SupplementaryGroups=video audio
NoNewPrivileges=true

[Install]
WantedBy=multi-user.target
EOF

cat > "$SERVER_COMMON/camcore-server.default" <<'EOF'
# Camcore Server V1.15 - configuração do serviço (/etc/default/camcore-server)
# Nome exibido na descoberta e no status do cliente:
#CAMCORE_DEVICE_NAME=Meu-Servidor
# Portas padrão:
#CAMCORE_WS_PORT=8765
#CAMCORE_DISCOVERY_PORT=8766
# Fonte de vídeo: dispositivo V4L2 (ex.: /dev/video0) ou "test" para testsrc2.
# Se não existir /dev/video0, o servidor usa testsrc2 automaticamente.
#CAMCORE_VIDEO_DEVICE=/dev/video0
# Áudio: silence (padrão), pulse, alsa ou lavfi:<fonte>
#CAMCORE_AUDIO_INPUT=pulse
EOF

cat > "$SERVER_COMMON/postinst" <<'EOF'
#!/bin/sh
# Camcore Server V1.15 - pos-instalacao
set +e
if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
    systemctl daemon-reload >/dev/null 2>&1 || true
    systemctl enable camcore-server.service >/dev/null 2>&1 || true
    systemctl restart camcore-server.service >/dev/null 2>&1 || true
fi
echo "Camcore Server V1.15 instalado. Servico: camcore-server (ws://0.0.0.0:8765, UDP 8766)"
exit 0
EOF
chmod 755 "$SERVER_COMMON/postinst"

cat > "$SERVER_COMMON/postrm" <<'EOF'
#!/bin/sh
# Camcore Server V1.15 - pos-remocao
set +e
case "$1" in
    0|remove|purge)
        if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
            systemctl disable --now camcore-server.service >/dev/null 2>&1 || true
            systemctl daemon-reload >/dev/null 2>&1 || true
        fi
        rm -f /etc/default/camcore-server 2>/dev/null || true
        ;;
esac
exit 0
EOF
chmod 755 "$SERVER_COMMON/postrm"

# Documentacao do servidor (tambem instalada em /usr/share/doc).
cat > "$SERVER_COMMON/README.md" <<'EOF'
# Camcore Server V1.15 (Rust)

Servidor headless para Linux que transforma uma câmera/microfone do computador
(ou uma fonte de teste) em um servidor Camcore compatível com o Camcore Client.

- WebSocket: `ws://0.0.0.0:8765`
- Descoberta UDP: `0.0.0.0:8766`
- Vídeo: H.264 Annex-B (Access Unit por frame) via `ffmpeg`/`libx264`
- Áudio: PCM s16le 48 kHz mono via `ffmpeg`
- Fonte de vídeo: `/dev/video0` (se existir) ou `testsrc2` (teste)
- Fonte de áudio: silêncio (`anullsrc`) por padrão; use `CAMCORE_AUDIO_INPUT=pulse` ou `alsa` para capturar o microfone

## Configuração

Edite `/etc/default/camcore-server` (Debian/Ubuntu/Fedora) e reinicie:

```bash
sudo systemctl restart camcore-server
```

Variáveis: `CAMCORE_DEVICE_NAME`, `CAMCORE_WS_PORT`, `CAMCORE_DISCOVERY_PORT`,
`CAMCORE_VIDEO_DEVICE` (`/dev/video0` ou `test`), `CAMCORE_AUDIO_INPUT`
(`silence`, `pulse`, `alsa` ou `lavfi:...`).

## Teste rápido

```bash
# O cliente V1.15 (ou V1.14/V1.13) descobre o servidor automaticamente na rede local.
# Em outra máquina:
./camcore_server_V1.15 --help   # (não há flags; execute sem argumentos)
```

Depende de `ffmpeg` com `libx264` em tempo de execução.
EOF

# ---------------------------------------------------------------------------
# Pacote .deb do servidor
# ---------------------------------------------------------------------------
log "Gerando .deb do servidor..."
SDEB="$BUILD/server-deb"
mkdir -p "$SDEB/DEBIAN" "$SDEB/usr/bin" "$SDEB/lib/systemd/system" "$SDEB/etc/default" "$SDEB/usr/share/doc/camcore-server"
install -m 755 "$SERVER_BIN" "$SDEB/usr/bin/camcore-server"
install -m 644 "$SERVER_COMMON/camcore-server.service" "$SDEB/lib/systemd/system/camcore-server.service"
install -m 644 "$SERVER_COMMON/camcore-server.default" "$SDEB/etc/default/camcore-server"
install -m 644 "$SERVER_COMMON/README.md" "$SDEB/usr/share/doc/camcore-server/README.md"
install -m 755 "$SERVER_COMMON/postinst" "$SDEB/DEBIAN/postinst"
install -m 755 "$SERVER_COMMON/postrm" "$SDEB/DEBIAN/postrm"
cat > "$SDEB/DEBIAN/control" <<EOF
Package: camcore-server
Version: $VERSION
Section: video
Priority: optional
Architecture: amd64
Depends: ffmpeg
Recommends: v4l2loopback-dkms | v4l2loopback-modules, pulseaudio-utils
Maintainer: Camcore <camcore@localhost>
Homepage: https://github.com/Solmus/Camcore-Suite
Description: Camcore Server V1.15 (Rust) - servidor de captura para o Camcore Client
 Servidor WebSocket (8765) e descoberta UDP (8766) com captura V4L2/teste
 codificada em H.264 e audio PCM 48 kHz via ffmpeg.
EOF
cat > "$SDEB/DEBIAN/conffiles" <<'EOF'
/etc/default/camcore-server
EOF
( cd "$SDEB" && find . -path ./DEBIAN -prune -o -type f -print0 | xargs -0 md5sum > DEBIAN/md5sums )
dpkg-deb --build --root-owner-group "$SDEB" "$DIST/server/camcore_server_V${VER}.deb" >/dev/null

# ---------------------------------------------------------------------------
# RPM do servidor
# ---------------------------------------------------------------------------
if rpmbuild_available; then
    log "Gerando .rpm do servidor..."
    install -m 755 "$SERVER_BIN" "$RPMTOP/SOURCES/camcore-server"
    install -m 644 "$SERVER_COMMON/camcore-server.service" "$RPMTOP/SOURCES/camcore-server.service"
    install -m 644 "$SERVER_COMMON/camcore-server.default" "$RPMTOP/SOURCES/camcore-server.default"
    install -m 644 "$SERVER_COMMON/README.md" "$RPMTOP/SOURCES/camcore-server-README.md"
    SERVER_SPEC="$RPMTOP/SPECS/camcore-server.spec"
    {
        cat <<EOF
Name: camcore-server
Version: $VERSION
Release: 1
Summary: Camcore Server V1.15 (Rust) - servidor de captura para o Camcore Client
License: MIT
URL: https://github.com/Solmus/Camcore-Suite
BuildArch: x86_64
AutoReqProv: no
Requires: ffmpeg

%description
Servidor WebSocket (8765) e descoberta UDP (8766) com captura V4L2/teste
codificada em H.264 e audio PCM 48 kHz via ffmpeg.

%install
install -d "%{buildroot}/usr/bin" "%{buildroot}/lib/systemd/system" "%{buildroot}/etc/default" "%{buildroot}/usr/share/doc/camcore-server"
install -m 755 %{_sourcedir}/camcore-server "%{buildroot}/usr/bin/camcore-server"
install -m 644 %{_sourcedir}/camcore-server.service "%{buildroot}/lib/systemd/system/camcore-server.service"
install -m 644 %{_sourcedir}/camcore-server.default "%{buildroot}/etc/default/camcore-server"
install -m 644 %{_sourcedir}/camcore-server-README.md "%{buildroot}/usr/share/doc/camcore-server/README.md"
EOF
        echo '%files'
        echo '/usr/bin/camcore-server'
        echo '/lib/systemd/system/camcore-server.service'
        echo '%config(noreplace) /etc/default/camcore-server'
        echo '/usr/share/doc/camcore-server/README.md'
        echo
        echo '%post'
        rpm_escape_script "$SERVER_COMMON/postinst"
        echo
        echo '%postun'
        rpm_escape_script "$SERVER_COMMON/postrm"
    } > "$SERVER_SPEC"
    if run_rpmbuild "$SERVER_SPEC" >/dev/null; then
        cp "$RPMTOP/RPMS/x86_64/camcore-server-${VERSION}-1.x86_64.rpm" "$DIST/server/camcore_server_V${VER}.rpm"
    else
        log "AVISO: falha ao gerar .rpm do servidor; continuando sem ele."
    fi
fi

# ---------------------------------------------------------------------------
# Binario + instalador .sh standalone do servidor
# ---------------------------------------------------------------------------
cp "$SERVER_BIN" "$DIST/server/camcore_server_V${VER}"
chmod 755 "$DIST/server/camcore_server_V${VER}"
cp "$SERVER_COMMON/camcore-server.service" "$DIST/server/camcore-server.service"
cp "$SERVER_COMMON/camcore-server.default" "$DIST/server/camcore-server.default"

# Aplicativo Android (Camcore Server V1.15) - gerado por android-server/gradlew assembleRelease.
if [ -f "$ANDROID_SERVER_APK" ]; then
    log "Copiando APK do Camcore Server Android..."
    install -m 644 "$ANDROID_SERVER_APK" "$DIST/server/Camcore_server_V${VER}.apk"
else
    log "AVISO: APK Android V${VER} não encontrado em $ANDROID_SERVER_APK"
    log "       Gere com: (cd android-server && ./gradlew assembleRelease --offline)"
fi

log "Gerando instalador .sh do servidor..."
SERVER_SH_TEMPLATE="$BUILD/server-installer.sh.in"
cat > "$SERVER_SH_TEMPLATE" <<'EOF'
#!/usr/bin/env bash
#
# Camcore Server V1.15 - instalador standalone para Linux (.sh)
# O binario do servidor vai embutido no final deste arquivo.
#
# Uso:
#   sudo bash camcore_server_V1.15.sh              (instalar + systemd)
#   sudo bash camcore_server_V1.15.sh --uninstall  (remover)
#
set -Eeuo pipefail

APP_NAME="Camcore Server V1.15"
BIN="/usr/bin/camcore-server"
SERVICE="/lib/systemd/system/camcore-server.service"
DEFAULT="/etc/default/camcore-server"
MARKER="__CAMCORE_SERVER_PAYLOAD_BELOW__"

log() { printf '\033[1;36m==>\033[0m %s\n' "$*"; }
err() { printf '\033[1;31m[x]\033[0m %s\n' "$*" >&2; }

SCRIPT_PATH="$(readlink -f "${BASH_SOURCE[0]:-$0}")"

if [ "${EUID:-$(id -u)}" -ne 0 ]; then
    if command -v sudo >/dev/null 2>&1; then
        log "Solicitando privilegios de administrador (sudo)..."
        exec sudo -E bash "$SCRIPT_PATH" "$@"
    fi
    err "Este instalador precisa ser executado como root."
    exit 1
fi

if [ "${1:-}" = "--uninstall" ]; then
    log "Removendo o ${APP_NAME}..."
    if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
        systemctl disable --now camcore-server.service >/dev/null 2>&1 || true
    fi
    rm -f "$BIN" "$SERVICE" "$DEFAULT" 2>/dev/null || true
    [ -d /usr/share/doc/camcore-server ] && rm -rf /usr/share/doc/camcore-server
    if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
        systemctl daemon-reload >/dev/null 2>&1 || true
    fi
    log "Remocao concluida."
    exit 0
fi

command -v ffmpeg >/dev/null 2>&1 || log "AVISO: ffmpeg nao encontrado; instale-o para a captura funcionar."

PAYLOAD_LINE="$(awk -v m="$MARKER" '$0 == m { print NR + 1; exit }' "$SCRIPT_PATH" || true)"
if [ -z "${PAYLOAD_LINE:-}" ]; then
    err "Payload nao encontrado neste arquivo."
    exit 1
fi

TMP_BIN="$(mktemp "${TMPDIR:-/tmp}/camcore-server.XXXXXX")"
trap 'rm -f "$TMP_BIN"' EXIT
tail -n +"$PAYLOAD_LINE" "$SCRIPT_PATH" > "$TMP_BIN"

install -d -m 755 /usr/bin
install -m 755 "$TMP_BIN" "$BIN"

if [ ! -f "$DEFAULT" ]; then
    install -d -m 755 /etc/default
    cat > "$DEFAULT" <<'DEFAULTEOF'
# Camcore Server V1.15 - configuracao do servico
#CAMCORE_DEVICE_NAME=Meu-Servidor
#CAMCORE_WS_PORT=8765
#CAMCORE_DISCOVERY_PORT=8766
#CAMCORE_VIDEO_DEVICE=/dev/video0
#CAMCORE_AUDIO_INPUT=silence
DEFAULTEOF
    chmod 644 "$DEFAULT"
fi

if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
    install -d -m 755 /lib/systemd/system
    cat > "$SERVICE" <<'SERVICEEOF'
[Unit]
Description=Camcore Server V1.15 (WebSocket + Discovery)
After=network-online.target sound.target
Wants=network-online.target

[Service]
Type=simple
EnvironmentFile=-/etc/default/camcore-server
ExecStart=/usr/bin/camcore-server
Restart=on-failure
RestartSec=2
SupplementaryGroups=video audio
NoNewPrivileges=true

[Install]
WantedBy=multi-user.target
SERVICEEOF
    chmod 644 "$SERVICE"
    systemctl daemon-reload >/dev/null 2>&1 || true
    systemctl enable camcore-server.service >/dev/null 2>&1 || true
    systemctl restart camcore-server.service >/dev/null 2>&1 || true
    log "Servico camcore-server habilitado e iniciado."
else
    log "systemd nao detectado; execute manualmente: camcore-server"
fi

log "${APP_NAME} instalado com sucesso!"
log "WebSocket: ws://0.0.0.0:8765 • Descoberta UDP: 8766"
log "Configuracao: $DEFAULT"
log "Desinstalar: sudo bash \"$SCRIPT_PATH\" --uninstall"

exit 0
__CAMCORE_SERVER_PAYLOAD_BELOW__
EOF
cat "$SERVER_SH_TEMPLATE" "$SERVER_BIN" > "$DIST/server/camcore_server_V${VER}.sh"
chmod 755 "$DIST/server/camcore_server_V${VER}.sh"

# ---------------------------------------------------------------------------
# Fontes
# ---------------------------------------------------------------------------
log "Gerando pacotes de codigo-fonte..."
mkdir -p "$BUILD/src"
tar -C "$ROOT" --exclude='rust/target' -cf - rust | gzip -9 > "$BUILD/src/rust.tar.gz"
cp "$BUILD/src/rust.tar.gz" "$DIST/client/camcore_client_V${VER}_src.tar.gz"
cp "$BUILD/src/rust.tar.gz" "$DIST/server/camcore_server_V${VER}_src.tar.gz"

# ---------------------------------------------------------------------------
# Documentacao
# ---------------------------------------------------------------------------
log "Escrevendo documentacao..."
cat > "$DIST/client/INSTALACAO-V${VER}.md" <<EOF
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
| \`camcore_client_V${VER}.deb\` | Ubuntu, Debian, Linux Mint, Pop!_OS, Zorin |
| \`camcore_client_V${VER}.rpm\` | Fedora, openSUSE, RHEL, Rocky, AlmaLinux |
| \`camcore_client_V${VER}.AppImage\` | Qualquer distro (executa sem instalar) |
| \`camcore_client_V${VER}.sh\` | Instalador standalone (AppImage embutido, não precisa de FUSE/rede) |
| \`camcore_client_V${VER}.png\` / \`.svg\` | Ícone/logo do aplicativo |
| \`camcore_client_V${VER}_src.tar.gz\` | Código-fonte Rust completo (cliente + servidor + UI) |
| \`SHA256SUMS\` | Conferência de integridade |

O cliente usa as bibliotecas do sistema **GTK 4** (\`libgtk-4-1\`) e
\`gdk-pixbuf\` e chama \`ffmpeg\` (preview e câmera virtual) e \`adb\` (USB).
Para o áudio, usa \`pw-play\` (PipeWire) com fallback automático para
\`paplay\` (PulseAudio), \`aplay\` (ALSA) ou \`ffplay\`. A interface é nativa em
Rust + GTK4, sem WebKitGTK. O pós-instalação configura o \`v4l2loopback\` em
\`/dev/video10\`.

## Instalação recomendada

### Ubuntu / Debian (.deb)
\`\`\`bash
sudo apt install ./camcore_client_V${VER}.deb
\`\`\`

### Fedora / openSUSE (.rpm)
\`\`\`bash
sudo dnf install ./camcore_client_V${VER}.rpm
# openSUSE: sudo zypper install ./camcore_client_V${VER}.rpm
\`\`\`

### Instalador standalone (.sh)
\`\`\`bash
bash camcore_client_V${VER}.sh
\`\`\`
Para desinstalar: \`sudo bash camcore_client_V${VER}.sh --uninstall\`.

### AppImage (sem instalar)
\`\`\`bash
chmod +x camcore_client_V${VER}.AppImage
./camcore_client_V${VER}.AppImage
\`\`\`

## Abrir pelo menu

Pesquise por **Camcore** ou **webcam**. O atalho usa:

\`\`\`ini
Name=Camcore Client V1.15
Exec="/opt/Camcore Client V1.15/camcore-client" %U
Icon=com.camcore.client
StartupWMClass=com.camcore.client
\`\`\`

## Câmera virtual

O pós-instalação configura o \`v4l2loopback\` em \`/dev/video10\` e adiciona os
usuários ao grupo \`video\`. Se necessário:

\`\`\`bash
sudo apt install v4l2loopback-dkms v4l2loopback-utils
sudo modprobe v4l2loopback video_nr=10 card_label="Camcore Virtual Cam" exclusive_caps=1
\`\`\`

Depois selecione **Camcore Camera** no OBS, Google Meet, Zoom ou Discord.

## Solução de problemas

1. Rode pelo terminal para ver a mensagem real:
   \`\`\`bash
   camcore-client
   # ou
   "/opt/Camcore Client V1.15/camcore-client"
   \`\`\`
2. Verifique dependências:
   \`\`\`bash
   ldd "/opt/Camcore Client V1.15/camcore-client" | grep -i 'not found'
   \`\`\`
3. Atualize caches do menu/ícones:
   \`\`\`bash
   sudo update-desktop-database /usr/share/applications
   sudo gtk-update-icon-cache -f -t /usr/share/icons/hicolor
   \`\`\`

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
- **Servidor Linux em Rust** (\`dist/V1.15/server/\`): WebSocket 8765,
  descoberta UDP 8766, captura V4L2 (ou \`testsrc2\`) em H.264 Annex-B e áudio
  PCM 48 kHz via \`ffmpeg\`, compatível com o protocolo do servidor Android.
- **Servidor Android V1.15 (APK)** em
  \`dist/V1.15/server/Camcore_server_V1.15.apk\`: captura nativa
  Camera2/MediaCodec, assinado com a mesma chave da V1.13.
- **Interface GTK4 responsiva**: barra inferior em duas linhas com ícones
  vetoriais desenhados em Cairo, textos e ícones que se adaptam à largura da
  janela (densidades compacta/miniatura), janela redimensionável e preview que
  preenche a área (**Preencher**) ou se ajusta sem cortes (**Ajustar**).
- **Áudio de baixa latência**: captura do microfone Android em blocos de 20 ms
  (\`VOICE_RECOGNITION\`, fallback \`MIC\`), envio direto pelo WebSocket ao
  player PCM dedicado no cliente (sem passar pela UI), fila curta de ~43 ms com
  descarte de atraso, pipe reduzido e backend \`pw-play\`/\`paplay\`/\`aplay\`/\`ffplay\`.
- **Preview e câmera virtual estáveis**: sincronização no primeiro IDR do
  H.264, leitura e escrita em tarefas separadas no ffmpeg e flags de baixa
  latência sem quebrar streams Android sem SPS/PPS inicial.
- Mantém descoberta automática, USB via ADB, reconexão, câmera virtual
  \`v4l2loopback\`, preview H.264 -> MJPEG, estatísticas e todos os controles
  (resolução, FPS, câmera, vídeo, microfone, rotação, flip, fit, autofoco).

## Integridade

Confira com:
\`\`\`bash
sha256sum -c SHA256SUMS
\`\`\`
EOF

cat > "$DIST/server/INSTALACAO-V${VER}.md" <<EOF
# Camcore Server V1.15 — servidor Linux (Rust) e servidor Android (APK)

Esta pasta contém o servidor nativo em Rust para Linux e o aplicativo
**Camcore Server** para Android (APK), ambos compatíveis com o protocolo
Camcore v2 e com o Camcore Client V1.15 (e anteriores).

## Arquivos desta pasta

| Arquivo | Uso |
|---|---|
| \`Camcore_server_V${VER}.apk\` | Aplicativo **Camcore Server** para Android 7.0+ (API 24), assinado |
| \`camcore_server_V${VER}.deb\` | Ubuntu/Debian (instala binário + serviço systemd) |
| \`camcore_server_V${VER}.rpm\` | Fedora/openSUSE/RHEL (instala binário + serviço systemd) |
| \`camcore_server_V${VER}.sh\` | Instalador standalone (binário embutido, sem FUSE/rede) |
| \`camcore_server_V${VER}\` | Binário avulso (executar direto, sem instalar) |
| \`camcore-server.service\` | Unidade systemd de referência |
| \`camcore-server.default\` | Exemplo de configuração \`/etc/default/camcore-server\` |
| \`camcore_server_V${VER}_src.tar.gz\` | Código-fonte Rust completo |
| \`SHA256SUMS\` | Conferência de integridade |

## O que o servidor faz

- Escuta WebSocket em \`ws://0.0.0.0:8765\` (protocolo Camcore v2).
- Responde descoberta UDP na porta \`8766\` (\`discover\` -> \`offer\`).
- Captura vídeo de \`/dev/video0\` (se existir) ou gera \`testsrc2\`, codifica em
  H.264 Annex-B (baseline, sem B-frames, keyframe ~1 s) e envia frames binários
  tipo 3.
- Gera/transporta áudio PCM mono 48 kHz (tipo 2). Por padrão envia silêncio;
  configure \`CAMCORE_AUDIO_INPUT=pulse\` ou \`alsa\` para o microfone real.
- Aceita os controles do cliente: \`resolution\`, \`fps\`, \`switch_camera\`,
  \`toggle_video\`, \`toggle_audio\`, \`auto_rotate\`, \`flip_h\`, \`flip_v\`,
  \`fit\`, \`autofocus\`, além de \`shutdown_session\`.
- Requer \`ffmpeg\` com \`libx264\` em tempo de execução.

## Servidor Android (APK)

\`Camcore_server_V${VER}.apk\` transforma o próprio smartphone Android em câmera
e microfone para o cliente Linux, com captura nativa Camera2/MediaCodec
(H.264 sem B-frames) e envio contínuo em segundo plano.

- Pacote: \`com.camcore.suite\`
- Versão: \`1.15\` (\`versionCode 15\`)
- Requisitos: Android 7.0+ (API 24)
- Assinatura: mesma chave da V1.13 (atualiza por cima mantendo os dados)
- Captura de áudio em blocos de 20 ms com \`VOICE_RECOGNITION\` (fallback
  \`MIC\`), mantendo microfone e vídeo locais sincronizados e reduzindo a
  latência até o cliente Linux
- **Proteção contra superaquecimento**: apagamento automático da tela após
  inatividade (Desligado, 30 s, 1 min, 2 min ou 5 min; padrão 1 min), com
  liberação do timeout do painel, preview oculto e renderização pausada sem
  interromper a transmissão

Instalação por USB (ADB):
\`\`\`bash
adb install -r Camcore_server_V${VER}.apk
\`\`\`
Ou copie o APK para o celular e abra-o permitindo a instalação de fontes
desconhecidas. Depois abra **Camcore Server** no celular e o **Camcore Client**
no Linux; o pareamento ocorre por USB (ADB) ou Wi-Fi na mesma rede.

## Instalação do servidor Linux

### Ubuntu / Debian
\`\`\`bash
sudo apt install ./camcore_server_V${VER}.deb
sudo systemctl status camcore-server
\`\`\`

### Fedora / openSUSE
\`\`\`bash
sudo dnf install ./camcore_server_V${VER}.rpm
sudo systemctl status camcore-server
\`\`\`

### Instalador standalone
\`\`\`bash
sudo bash camcore_server_V${VER}.sh
# desinstalar: sudo bash camcore_server_V${VER}.sh --uninstall
\`\`\`

### Binário avulso
\`\`\`bash
chmod +x camcore_server_V${VER}
./camcore_server_V${VER}
\`\`\`

## Configuração (\`/etc/default/camcore-server\`)

| Variável | Padrão | Descrição |
|---|---|---|
| \`CAMCORE_DEVICE_NAME\` | hostname | Nome na descoberta e no status |
| \`CAMCORE_WS_PORT\` | \`8765\` | Porta WebSocket |
| \`CAMCORE_DISCOVERY_PORT\` | \`8766\` | Porta UDP de descoberta |
| \`CAMCORE_VIDEO_DEVICE\` | \`/dev/video0\` ou \`test\` | Dispositivo V4L2 ou \`test\` (\`testsrc2\`) |
| \`CAMCORE_AUDIO_INPUT\` | \`silence\` | \`silence\`, \`pulse\`, \`alsa\` ou \`lavfi:...\` |

Após alterar: \`sudo systemctl restart camcore-server\`.

## Teste rápido

No cliente V1.15, o servidor aparece automaticamente na descoberta (mesma rede
local) ou pode ser conectado por IP (\`ws://IP:8765\`). Em uma máquina só, use
\`IP 127.0.0.1\`.

## Integridade

\`\`\`bash
sha256sum -c SHA256SUMS
\`\`\`
EOF

cat > "$DIST/README.md" <<EOF
# Camcore Suite V1.15 (Rust)

- **\`client/\`** — Camcore Client V1.15 em Rust + GTK4 nativo (interface leve,
  menor consumo de RAM, suporte a 2K): \`.deb\`, \`.rpm\`, \`.AppImage\`, \`.sh\`,
  ícones, documentação e \`SHA256SUMS\`.
- **\`server/\`** — Camcore Server V1.15: servidor Linux em Rust (WebSocket 8765 +
  descoberta UDP 8766 + captura H.264/PCM via ffmpeg) com \`.deb\`, \`.rpm\`,
  \`.sh\`, binário e unidade systemd; e o aplicativo Android
  \`Camcore_server_V1.15.apk\` (Camera2/MediaCodec nativo, Android 7.0+),
  documentação e \`SHA256SUMS\`, com proteção contra superaquecimento no
  servidor Android (apagamento automático configurável da tela).

Veja \`client/INSTALACAO-V1.15.md\` e \`server/INSTALACAO-V1.15.md\`.
O código-fonte fica em \`rust/\` na raiz do repositório.
EOF

# ---------------------------------------------------------------------------
# Checksums
# ---------------------------------------------------------------------------
log "Gerando SHA256SUMS..."
( cd "$DIST/client" && ls -1 | grep -v '^SHA256SUMS$' | sort | xargs sha256sum > SHA256SUMS )
( cd "$DIST/server" && ls -1 | grep -v '^SHA256SUMS$' | sort | xargs sha256sum > SHA256SUMS )

log "Concluído: $DIST"
find "$DIST" -maxdepth 2 -type f -printf '%P\t%s bytes\n' | sort
