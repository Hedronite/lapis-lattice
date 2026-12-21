#!/usr/bin/env bash
# Assemble a self-contained macOS Lapis.app from a desktop-enabled lapis binary.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: bundle-macos.sh --binary PATH [OPTIONS]

Build Lapis.app with all ten macOS icon sizes, an Info.plist, optional PDFium
and libghostty-vt runtimes, and nested ad-hoc code signatures.

Options:
  --binary PATH       Desktop-enabled arm64 `lapis` binary (required)
  --version SEMVER    Bundle version (default: version from Cargo.toml)
  --pdfium-dir DIR    Prepared PDFium runtime directory
                      (libpdfium.dylib, licenses/, pdfium-runtime.json)
  --ghostty-vt-dir DIR
                      Prepared libghostty-vt runtime directory from
                      ghostty-vt-runtime.py (lib/ symlink chain + LICENSE)
  --out PATH          Output bundle path (default: dist/Lapis.app)
  --install           Install to /Applications/Lapis.app unless --out is given
  -h, --help          Show this help
EOF
}

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "$script_dir/.." && pwd)"
binary=""
version=""
pdfium_dir=""
ghostty_vt_dir=""
out=""
out_set=0
install_app=0

while (($#)); do
    case "$1" in
        --binary)
            [[ $# -ge 2 ]] || { echo "bundle-macos: --binary needs a path" >&2; exit 2; }
            binary="$2"
            shift 2
            ;;
        --binary=*) binary="${1#*=}"; shift ;;
        --version)
            [[ $# -ge 2 ]] || { echo "bundle-macos: --version needs a value" >&2; exit 2; }
            version="$2"
            shift 2
            ;;
        --version=*) version="${1#*=}"; shift ;;
        --pdfium-dir)
            [[ $# -ge 2 ]] || { echo "bundle-macos: --pdfium-dir needs a path" >&2; exit 2; }
            pdfium_dir="$2"
            shift 2
            ;;
        --pdfium-dir=*) pdfium_dir="${1#*=}"; shift ;;
        --ghostty-vt-dir)
            [[ $# -ge 2 ]] || { echo "bundle-macos: --ghostty-vt-dir needs a path" >&2; exit 2; }
            ghostty_vt_dir="$2"
            shift 2
            ;;
        --ghostty-vt-dir=*) ghostty_vt_dir="${1#*=}"; shift ;;
        --out)
            [[ $# -ge 2 ]] || { echo "bundle-macos: --out needs a path" >&2; exit 2; }
            out="$2"
            out_set=1
            shift 2
            ;;
        --out=*) out="${1#*=}"; out_set=1; shift ;;
        --install) install_app=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *)
            echo "bundle-macos: unknown argument: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if [[ -z "$binary" ]]; then
    echo "bundle-macos: --binary is required" >&2
    usage >&2
    exit 2
fi
if [[ ! -f "$binary" || ! -x "$binary" ]]; then
    echo "bundle-macos: binary is not an executable file: $binary" >&2
    exit 1
fi
if ((install_app)) && ((out_set == 0)); then
    out="/Applications/Lapis.app"
fi
if [[ -z "$out" ]]; then
    out="$repo_root/dist/Lapis.app"
fi
if [[ -z "$version" ]]; then
    version="$(sed -n 's/^version *= *"\([^"]*\)".*/\1/p' "$repo_root/Cargo.toml" | head -n 1 || true)"
fi
if [[ -z "$version" ]]; then
    echo "bundle-macos: could not read version from Cargo.toml; pass --version" >&2
    exit 1
fi
if [[ ! "$version" =~ ^[0-9A-Za-z._+-]+$ ]]; then
    echo "bundle-macos: invalid version: $version" >&2
    exit 1
fi
if [[ -n "$pdfium_dir" ]]; then
    if [[ ! -d "$pdfium_dir" ]]; then
        echo "bundle-macos: PDFium directory not found: $pdfium_dir" >&2
        exit 1
    fi
    pdfium_dir="$(cd "$pdfium_dir" && pwd)"
    if [[ ! -f "$pdfium_dir/libpdfium.dylib" || ! -d "$pdfium_dir/licenses" ||
          ! -f "$pdfium_dir/pdfium-runtime.json" ]]; then
        echo "bundle-macos: PDFium directory needs libpdfium.dylib, licenses/, and pdfium-runtime.json" >&2
        exit 1
    fi
fi
vt_lib_dir=""
vt_license=""
if [[ -n "$ghostty_vt_dir" ]]; then
    if [[ ! -d "$ghostty_vt_dir" ]]; then
        echo "bundle-macos: libghostty-vt directory not found: $ghostty_vt_dir" >&2
        exit 1
    fi
    ghostty_vt_dir="$(cd "$ghostty_vt_dir" && pwd)"
    vt_lib_dir="$ghostty_vt_dir/lib"
    if [[ ! -d "$vt_lib_dir" ]]; then
        vt_lib_dir="$ghostty_vt_dir"
    fi
    if [[ ! -f "$vt_lib_dir/libghostty-vt.1.1.0.dylib" || ! -L "$vt_lib_dir/libghostty-vt.1.dylib" ||
          ! -L "$vt_lib_dir/libghostty-vt.dylib" ]]; then
        echo "bundle-macos: libghostty-vt directory needs libghostty-vt.1.1.0.dylib and .1/.dylib symlinks" >&2
        exit 1
    fi
    if [[ "$(readlink "$vt_lib_dir/libghostty-vt.1.dylib")" != "libghostty-vt.1.1.0.dylib" ||
          "$(readlink "$vt_lib_dir/libghostty-vt.dylib")" != "libghostty-vt.1.dylib" ]]; then
        echo "bundle-macos: libghostty-vt symlink chain must be relative and versioned" >&2
        exit 1
    fi
    for candidate in "$ghostty_vt_dir/LICENSE" "$ghostty_vt_dir/libghostty-vt-LICENSE" "$vt_lib_dir/LICENSE"; do
        if [[ -f "$candidate" ]]; then
            vt_license="$candidate"
            break
        fi
    done
    if [[ -z "$vt_license" ]]; then
        echo "bundle-macos: libghostty-vt LICENSE not found in $ghostty_vt_dir" >&2
        exit 1
    fi
fi
for tool in sips iconutil plutil codesign; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "bundle-macos: required tool not found: $tool" >&2
        exit 1
    fi
done
icon="$repo_root/assets/lapis-app-icon.png"
if [[ ! -f "$icon" ]]; then
    echo "bundle-macos: icon not found: $icon" >&2
    exit 1
fi

tmp="$(mktemp -d "${TMPDIR:-/tmp}/lapis-app.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT
stage="$tmp/Lapis.app"
contents="$stage/Contents"
macos="$contents/MacOS"
resources="$contents/Resources"
frameworks="$contents/Frameworks"
iconset="$tmp/Lapis.iconset"
mkdir -p "$macos" "$resources" "$frameworks" "$iconset"
install -m 0755 "$binary" "$macos/lapis"

sizes=(16 32 32 64 128 256 256 512 512 1024)
names=(
    icon_16x16.png
    icon_16x16@2x.png
    icon_32x32.png
    icon_32x32@2x.png
    icon_128x128.png
    icon_128x128@2x.png
    icon_256x256.png
    icon_256x256@2x.png
    icon_512x512.png
    icon_512x512@2x.png
)
for i in "${!sizes[@]}"; do
    dest="$iconset/${names[$i]}"
    cp "$icon" "$dest"
    sips -z "${sizes[$i]}" "${sizes[$i]}" "$dest" >/dev/null
done
iconutil -c icns "$iconset" -o "$resources/Lapis.icns"
if [[ ! -s "$resources/Lapis.icns" ]]; then
    echo "bundle-macos: iconutil produced an empty Lapis.icns" >&2
    exit 1
fi

cat > "$contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Lapis</string>
    <key>CFBundleDisplayName</key>
    <string>Lapis</string>
    <key>CFBundleIdentifier</key>
    <string>org.lapis-lattice.lapis</string>
    <key>CFBundleExecutable</key>
    <string>lapis</string>
    <key>CFBundleIconFile</key>
    <string>Lapis</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF
plutil -lint "$contents/Info.plist" >/dev/null

if [[ -n "$pdfium_dir" ]]; then
    install -m 0755 "$pdfium_dir/libpdfium.dylib" "$frameworks/libpdfium.dylib"
    mkdir -p "$resources/pdfium"
    cp -R "$pdfium_dir/licenses" "$resources/pdfium/licenses"
    install -m 0644 "$pdfium_dir/pdfium-runtime.json" "$resources/pdfium/pdfium-runtime.json"
fi

if [[ -n "$ghostty_vt_dir" ]]; then
    install -m 0755 "$vt_lib_dir/libghostty-vt.1.1.0.dylib" "$frameworks/libghostty-vt.1.1.0.dylib"
    ln -sfn libghostty-vt.1.1.0.dylib "$frameworks/libghostty-vt.1.dylib"
    ln -sfn libghostty-vt.1.dylib "$frameworks/libghostty-vt.dylib"
    mkdir -p "$resources/licenses"
    install -m 0644 "$vt_license" "$resources/licenses/libghostty-vt-LICENSE"
fi

if [[ -n "$pdfium_dir" ]]; then
    codesign --force --sign - "$frameworks/libpdfium.dylib" >/dev/null
fi
if [[ -n "$ghostty_vt_dir" ]]; then
    codesign --force --sign - "$frameworks/libghostty-vt.1.1.0.dylib" >/dev/null
fi
codesign --force --sign - "$macos/lapis" >/dev/null
codesign --force --sign - "$stage" >/dev/null
codesign --verify --deep --strict "$stage"
if [[ -n "$(find "$stage" -type f -name nu -print -quit)" ]]; then
    echo "bundle-macos: refusing to bundle a nu binary; it is installed lazily" >&2
    exit 1
fi

mkdir -p "$(dirname "$out")"
rm -rf "$out"
mv "$stage" "$out"
codesign --verify --deep --strict "$out"
echo "bundle-macos: wrote $out"
