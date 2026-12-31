#!/usr/bin/env bash
set -euo pipefail

source_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
app_dir="$HOME/janua"
desktop_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"

for file in janua icon.png ladybird/libexec/ladybird-{hub,render} ladybird/share/Lagom/ladybird/WebCompat.json; do
    if [[ ! -f "$source_dir/$file" ]]; then
        printf 'Extract the full release before running setup. %s is missing.\n' "$file" >&2
        exit 1
    fi
done

mkdir -p -- "$app_dir" "$desktop_dir"
if [[ ! "$source_dir" -ef "$app_dir" ]]; then
    stage=$(mktemp -d "$app_dir/.install.XXXXXXXX")
    cleanup() {
        if [[ -d "$stage/previous" && ! -e "$app_dir/ladybird" ]]; then
            mv -T -- "$stage/previous" "$app_dir/ladybird"
        fi

        rm -rf -- "$stage"
    }

    trap cleanup EXIT
    cp -R -- "$source_dir"/{janua,icon.png,ladybird} "$stage/"
    chmod +x "$stage/janua" "$stage"/ladybird/libexec/ladybird-*
    "$stage/ladybird/libexec/ladybird-hub" --version >/dev/null

    if [[ -e "$app_dir/ladybird" ]]; then
        if [[ -L "$app_dir/ladybird" || ! -f "$app_dir/ladybird/libexec/ladybird-hub" ]]; then
            printf 'Cannot replace an unrecognized folder at %s/ladybird.\n' "$app_dir" >&2
            exit 1
        fi

        mv -T -- "$app_dir/ladybird" "$stage/previous"
    fi

    mv -T -- "$stage/ladybird" "$app_dir/ladybird"
    mv -- "$stage"/{icon.png,janua} "$app_dir/"
else
    chmod +x "$app_dir/janua" "$app_dir"/ladybird/libexec/ladybird-*
fi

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
