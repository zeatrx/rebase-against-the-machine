#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "$0")"
app=rebase-against-the-machine
id=io.rebaseagainstthemachine.Editor
bin="$HOME/.local/bin/$app"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
launcher="$data/applications/$id.desktop"

cargo build --release --locked --bin "$app"
install -Dm755 "${CARGO_TARGET_DIR:-target}/release/$app" "$bin"
install -Dm644 assets/ratm-twig.svg "$data/icons/hicolor/scalable/apps/$id.svg"

# Ubuntu's desktop session may not have ~/.local/bin on PATH.
mkdir -p "$data/applications"
while IFS= read -r line; do
    case "$line" in
        Exec=*) printf 'Exec="%s" %%f\n' "$bin" ;;
        *) printf '%s\n' "$line" ;;
    esac
done < "assets/$id.desktop" > "$launcher"

echo "Installed Rebase Against the Machine. Find it in the Applications menu."
