#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

export MACOSX_DEPLOYMENT_TARGET=13.0
export RUSTFLAGS="--remap-path-prefix=$HOME=~"

bundle=dist/smoothscroll.app
binary="$bundle/Contents/MacOS/smoothscroll"
if [[ -L dist || -L "$bundle" ]]; then
    echo "Refusing to build through a symlink in the output path." >&2
    exit 1
fi
if [[ -d "$bundle" ]]; then
    links=$(find "$bundle" \( -type l -o \( -type f -links +1 \) \) -print)
    if [[ -n "$links" ]]; then
        echo "Refusing to overwrite linked files in $bundle." >&2
        exit 1
    fi
fi
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
targets=$(rustup target list --installed)
target_dir=$(cargo metadata --locked --no-deps --format-version 1 | plutil -extract target_directory raw -o - -)
if grep -qx 'aarch64-apple-darwin' <<<"$targets" && grep -qx 'x86_64-apple-darwin' <<<"$targets"; then
    echo "Building universal (arm64 and x86_64)"
    cargo build --release --locked -p app --target aarch64-apple-darwin --target x86_64-apple-darwin
    lipo -create "$target_dir"/{aarch64,x86_64}-apple-darwin/release/smoothscroll -output "$binary"
else
    host=$(rustc --print host-tuple)
    echo "Building $host"
    cargo build --release --locked -p app --target "$host"
    install -m 755 "$target_dir/$host/release/smoothscroll" "$binary"
fi

version=$(cargo pkgid --locked -p app | sed -E 's/^.*[#@]//')
sed "s/@VERSION@/$version/g" scripts/Info.plist > "$bundle/Contents/Info.plist"
install -m 644 assets/icon/AppIcon.icns "$bundle/Contents/Resources/AppIcon.icns"

identity=${SIGN_IDENTITY:-}
if [[ -z "$identity" ]]; then
    identity=$(security find-identity -v -p codesigning | awk -F'"' '$2 ~ /^Apple Development:/ && !found {print $2; found=1}') || identity=
fi
if [[ -z "$identity" || "$identity" == - ]]; then
    echo "WARNING: Ad-hoc signing resets the Accessibility grant on each rebuild." >&2
    identity=-
fi
codesign --force --sign "$identity" --options runtime "${1:---timestamp=none}" "$bundle"
