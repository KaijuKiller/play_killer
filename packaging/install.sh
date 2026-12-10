#!/bin/sh
# Installs play_killer for the current user (~/.local). Run with --uninstall to remove.
# ./install.sh --udev additionally installs controller udev rules system-wide (uses sudo);
# needed for in-game remapping (/dev/uinput) and for Steam Controller / Deck / DualSense access.
set -e
BIN="${XDG_BIN_HOME:-$HOME/.local/bin}"
APPS="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
ICONS="${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/scalable/apps"
HERE="$(cd "$(dirname "$0")" && pwd)"
RULES=/etc/udev/rules.d/70-play-killer-controllers.rules
if [ "$1" = "--udev" ]; then
    sudo install -m644 "$HERE/70-play-killer-controllers.rules" "$RULES"
    echo uinput | sudo tee /etc/modules-load.d/play-killer-uinput.conf >/dev/null
    sudo modprobe uinput || true
    sudo udevadm control --reload-rules && sudo udevadm trigger
    echo "Installed $RULES — reconnect your controller (log out and back in if remapping still can't open /dev/uinput)."
    exit 0
fi
if [ "$1" = "--uninstall" ]; then
    [ -f "$RULES" ] && sudo rm -f "$RULES" /etc/modules-load.d/play-killer-uinput.conf && sudo udevadm control --reload-rules
    rm -f "$BIN/play_killer" "$APPS/play_killer.desktop" "$ICONS/play_killer.svg"
    echo "play_killer removed (your library in ~/.config/play_killer was kept)."
    exit 0
fi
mkdir -p "$BIN" "$APPS" "$ICONS"
install -m755 "$HERE/play_killer" "$BIN/play_killer"
install -m644 "$HERE/play_killer.svg" "$ICONS/play_killer.svg"
sed "s|^Exec=.*|Exec=$BIN/play_killer|" "$HERE/play_killer.desktop" > "$APPS/play_killer.desktop"
echo "Installed to $BIN/play_killer"
# The offline version carries a Proton build: copy it to where the installed play_killer looks.
BUNDLED="$HERE/play_killer_data/data/runners/proton"
RUNNERS="${XDG_DATA_HOME:-$HOME/.local/share}/play_killer/runners/proton"
for d in "$BUNDLED"/*/; do
    [ -x "${d}proton" ] || continue
    n=$(basename "$d")
    if [ -e "$RUNNERS/$n" ]; then
        echo "$n is already in $RUNNERS"
    else
        mkdir -p "$RUNNERS"
        echo "Copying $n to $RUNNERS…"
        cp -a "$d" "$RUNNERS/$n"
    fi
done
case ":$PATH:" in *":$BIN:"*) ;; *) echo "Note: add $BIN to your PATH to run 'play_killer' from any terminal.";; esac
