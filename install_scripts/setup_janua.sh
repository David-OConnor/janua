#!/usr/bin/env bash
set -euo pipefail

source_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
app_dir="$HOME/janua"
desktop_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"

for file in janua icon.png; do
    if [[ ! -f "$source_dir/$file" ]]; then
        printf 'Extract the release before running setup. %s is missing.\n' "$file" >&2
        exit 1
    fi
done

mkdir -p -- "$app_dir" "$desktop_dir"
for file in janua icon.png; do
    if [[ ! "$source_dir/$file" -ef "$app_dir/$file" ]]; then
        cp -- "$source_dir/$file" "$app_dir/$file"
    fi
done
chmod +x "$app_dir/janua"

cat > "$desktop_dir/janua.desktop" <<EOF
[Desktop Entry]
Name=Janua
Exec="$app_dir/janua" %u
Icon=$app_dir/icon.png
Path=$app_dir
Type=Application
Terminal=false
Categories=Network;WebBrowser;
Comment=Janua web browser
EOF

printf 'Janua is installed in %s.\n' "$app_dir"
