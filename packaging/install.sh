#!/bin/sh
# Installs linak-ctrl for the current user and starts it at every login.
#
#   ./install.sh               install (or upgrade)
#   ./install.sh --uninstall   remove
#
# Looks for the binary and linak-ctrl.desktop next to this script (release
# archive layout); BIN overrides the binary's path (used by `make install`).
# PREFIX (default ~/.local) and AUTOSTART choose where files go.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
PREFIX=${PREFIX:-$HOME/.local}
AUTOSTART=${AUTOSTART:-${XDG_CONFIG_HOME:-$HOME/.config}/autostart}
BIN=${BIN:-$here/linak-ctrl}

case "${1:-}" in
--uninstall)
	rm -f "$PREFIX/bin/linak-ctrl" "$AUTOSTART/linak-ctrl.desktop"
	echo "Removed linak-ctrl. The config stays in ~/.config/linak-ctrl/."
	exit 0
	;;
"") ;;
*)
	echo "usage: $0 [--uninstall]" >&2
	exit 2
	;;
esac

if [ ! -x "$BIN" ]; then
	echo "linak-ctrl binary not found at $BIN" >&2
	exit 1
fi

# install(1) replaces the file instead of writing into it, so upgrading
# while the app runs is safe; the new version starts at the next launch.
install -Dm755 "$BIN" "$PREFIX/bin/linak-ctrl"
install -Dm644 "$here/linak-ctrl.desktop" "$AUTOSTART/linak-ctrl.desktop"
sed -i "s|^Exec=.*|Exec=$PREFIX/bin/linak-ctrl|" "$AUTOSTART/linak-ctrl.desktop"

echo "Installed $PREFIX/bin/linak-ctrl; it starts at every login."
echo "To start it now: $PREFIX/bin/linak-ctrl &"
