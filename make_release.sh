#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
app_name="janua"

# The version is defined in one place only: Cargo.toml's `[package] version`. Read it from there,
# so a release never ships under a version that disagrees with the one the app reports.
# Archive names use underscores, e.g. 0.1.0 -> 0_1_0.
version=$(awk '
    /^\[package\][[:space:]]*$/ { in_package = 1; next }
    /^[[:space:]]*\[/ { in_package = 0 }
    in_package && /^[[:space:]]*version[[:space:]]*=/ {
        split($0, parts, "\""); print parts[2]; exit
    }
' Cargo.toml | tr '.' '_')
if [[ -z "$version" ]]; then
    echo "Could not read the version from Cargo.toml" >&2
    exit 1
fi

# Use the relocatable AppImage. The build host needn't be able to run the Hub.
engine=$(sed -n 's/^const VERSION: &str = "\([^"]*\)";.*/\1/p' src/engine/mod.rs)
arch=$(uname -m)
# https://download.ladybird.org/releases.json
case "$engine-$arch" in
    2026.53.0-x86_64) sha256=9afb46466be0ee72a936a8300e0a0c050c8bc0c2cefa3e737aaac84b98c84813 ;;
    2026.53.0-aarch64) sha256=5f5f59ce500b424d3364c77c333f1ce3aed2f54cb0302c712b1dcc1b28b0694f ;;
    *) echo "Missing Ladybird AppImage checksum for $engine ($arch)." >&2; exit 1 ;;
esac

cargo build --release

work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
image="ladybird-$engine-Linux-$arch.AppImage"
mkdir -p target
if [[ -f target/$image ]]; then
    cp -- "target/$image" "$work/$image"
else
    curl -fL "https://download.ladybird.org/linux/$engine/$image" -o "$work/$image"
fi
(
    cd "$work"
    echo "$sha256  $image" | sha256sum -c -
    chmod +x "$image"
    "./$image" --appimage-extract >/dev/null
)
if [[ ! -f target/$image ]]; then
    mv -- "$work/$image" "target/$image"
fi

stage="$work/release"
runtime="$stage/ladybird"
usr="$work/squashfs-root/usr"
mkdir -p "$runtime"/{lib,libexec,share/Lagom,share/doc}
install -m 755 "${CARGO_TARGET_DIR:-target}/release/$app_name" "$stage/"
cp README.md resources/icon.png "$stage/"
setup="setup_${app_name}.sh"
sed 's/\r$//' "install_scripts/$setup" > "$stage/$setup"
chmod +x "$stage/$setup"

# Keep the helpers' relative library and resource paths. Omit the AppImage updater marker.
cp "$usr"/libexec/ladybird-{audio,camera,gpu,hub,image,media,net,probe} \
   "$usr"/libexec/ladybird-{render,screen,symbolizer,video,webrtc} "$runtime/libexec/"
cp -R "$usr"/share/Lagom/{fonts,icons,ladybird,themes} "$runtime/share/Lagom/"

# FFmpeg is loaded on demand. Follow ELF dependencies only within the AppImage,
# copying each library once under the name the loader uses.
cp -L "$usr"/lib/{libavcodec-ladybird.so.63,libswresample-ladybird.so.7} "$runtime/lib/"
pending=("$runtime"/libexec/* "$runtime"/lib/*)
while (( ${#pending[@]} )); do
    needed=$(LC_ALL=C readelf -d "${pending[@]}" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p' | sort -u)
    pending=()
    for lib in $needed; do
        if [[ -f "$usr/lib/$lib" && ! -f "$runtime/lib/$lib" ]]; then
            cp -L "$usr/lib/$lib" "$runtime/lib/"
            pending+=("$runtime/lib/$lib")
        fi
    done
done

# Copyright notices for the bundled system libraries.
cp -R "$usr"/share/doc/lib{apparmor1,asyncns0,cap2,dbus-1-3,flac12t64,gcrypt20,lz4-1,lzma5} \
      "$usr"/share/doc/lib{mp3lame0,mpg123-0t64,ogg0,opus0,pulse0,sndfile1,systemd0} \
      "$usr"/share/doc/lib{vorbis0a,vorbisenc2,vulkan1,zstd1} "$runtime/share/doc/"

(cd "$stage" && zip -qr "$work/release.zip" .)
mv -- "$work/release.zip" "${app_name}_${version}_linux.zip"
