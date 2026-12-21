#!/usr/bin/env bash
# Install the Lapis desktop binary, optional PDFium/libghostty-vt runtimes, icon and .desktop entry.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: install-desktop-linux.sh [--binary PATH] [--pdfium-dir DIR] [--ghostty-vt-dir DIR]

Install the Linux desktop app for the current user:
  binary    -> ${LAPIS_BIN:-$HOME/.local/bin}/lapis
  PDFium    -> sibling libpdfium.so and pdfium/{licenses,pdfium-runtime.json} when provided
  Ghostty   -> sibling libghostty-vt.so.1.1.0 + .so.1/.so symlinks + LICENSE when provided
  icon      -> ${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/1024x1024/apps/lapis.png
  launcher  -> ${XDG_DATA_HOME:-$HOME/.local/share}/applications/lapis.desktop

Options:
  --binary PATH       lapis desktop binary (default: sibling lapis, then target/release/lapis)
  --pdfium-dir DIR    Prepared PDFium runtime directory
  --ghostty-vt-dir DIR
                      Prepared libghostty-vt runtime directory (lib/ chain + LICENSE)
  -h, --help          Show this help
EOF
}

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_root="$(cd "$script_dir/.." && pwd)"
binary=""
pdfium_dir=""
ghostty_vt_dir=""

while (($#)); do
    case "$1" in
        --binary)
            [[ $# -ge 2 ]] || { echo "install-desktop-linux: --binary needs a path" >&2; exit 2; }
            binary="$2"
            shift 2
            ;;
        --binary=*) binary="${1#*=}"; shift ;;
        --pdfium-dir)
            [[ $# -ge 2 ]] || { echo "install-desktop-linux: --pdfium-dir needs a path" >&2; exit 2; }
            pdfium_dir="$2"
            shift 2
            ;;
        --pdfium-dir=*) pdfium_dir="${1#*=}"; shift ;;
        --ghostty-vt-dir)
            [[ $# -ge 2 ]] || { echo "install-desktop-linux: --ghostty-vt-dir needs a path" >&2; exit 2; }
            ghostty_vt_dir="$2"
            shift 2
            ;;
        --ghostty-vt-dir=*) ghostty_vt_dir="${1#*=}"; shift ;;
        -h|--help) usage; exit 0 ;;
        *)
            echo "install-desktop-linux: unknown argument: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if [[ -z "$binary" ]]; then
    if [[ -f "$script_dir/lapis" ]]; then
        binary="$script_dir/lapis"
    elif [[ -f "$repo_root/target/release/lapis" ]]; then
        binary="$repo_root/target/release/lapis"
    fi
fi
if [[ -z "$binary" || ! -f "$binary" || ! -x "$binary" ]]; then
    echo "install-desktop-linux: lapis desktop binary not found or not executable: ${binary:-<missing>}" >&2
    exit 1
fi
binary="$(cd "$(dirname "$binary")" && pwd)/$(basename "$binary")"
binary_dir="$(dirname "$binary")"

lib_src=""
licenses_src=""
manifest_src=""
if [[ -n "$pdfium_dir" ]]; then
    if [[ ! -d "$pdfium_dir" ]]; then
        echo "install-desktop-linux: PDFium directory not found: $pdfium_dir" >&2
        exit 1
    fi
    pdfium_dir="$(cd "$pdfium_dir" && pwd)"
    lib_src="$pdfium_dir/libpdfium.so"
    licenses_src="$pdfium_dir/licenses"
    manifest_src="$pdfium_dir/pdfium-runtime.json"
    if [[ ! -f "$lib_src" || ! -d "$licenses_src" || ! -f "$manifest_src" ]]; then
        echo "install-desktop-linux: PDFium directory needs libpdfium.so, licenses/, and pdfium-runtime.json" >&2
        exit 1
    fi
elif [[ -f "$binary_dir/libpdfium.so" ]]; then
    lib_src="$binary_dir/libpdfium.so"
    licenses_src="$binary_dir/pdfium/licenses"
    manifest_src="$binary_dir/pdfium/pdfium-runtime.json"
    if [[ ! -d "$licenses_src" || ! -f "$manifest_src" ]]; then
        echo "install-desktop-linux: sibling libpdfium.so needs pdfium/licenses/ and pdfium/pdfium-runtime.json" >&2
        exit 1
    fi
fi

ghostty_vt_src_dir=""
ghostty_vt_license=""
if [[ -n "$ghostty_vt_dir" ]]; then
    if [[ ! -d "$ghostty_vt_dir" ]]; then
        echo "install-desktop-linux: libghostty-vt directory not found: $ghostty_vt_dir" >&2
        exit 1
    fi
    ghostty_vt_dir="$(cd "$ghostty_vt_dir" && pwd)"
    ghostty_vt_src_dir="$ghostty_vt_dir/lib"
    if [[ ! -d "$ghostty_vt_src_dir" ]]; then
        ghostty_vt_src_dir="$ghostty_vt_dir"
    fi
    for candidate in "$ghostty_vt_dir/LICENSE" "$ghostty_vt_dir/lib/LICENSE" "$ghostty_vt_dir/libghostty-vt-LICENSE"; do
        if [[ -f "$candidate" ]]; then
            ghostty_vt_license="$candidate"
            break
        fi
    done
elif [[ -f "$binary_dir/libghostty-vt.so.1.1.0" ]]; then
    ghostty_vt_src_dir="$binary_dir"
    for candidate in "$binary_dir/libghostty-vt-LICENSE" "$binary_dir/licenses/libghostty-vt-LICENSE"; do
        if [[ -f "$candidate" ]]; then
            ghostty_vt_license="$candidate"
            break
        fi
    done
fi
if [[ -n "$ghostty_vt_src_dir" ]]; then
    if [[ ! -f "$ghostty_vt_src_dir/libghostty-vt.so.1.1.0" ||
          ! -L "$ghostty_vt_src_dir/libghostty-vt.so.1" ||
          ! -L "$ghostty_vt_src_dir/libghostty-vt.so" ]]; then
        echo "install-desktop-linux: libghostty-vt needs libghostty-vt.so.1.1.0 and .so.1/.so symlinks" >&2
        exit 1
    fi
    if [[ "$(readlink "$ghostty_vt_src_dir/libghostty-vt.so.1")" != "libghostty-vt.so.1.1.0" ||
          "$(readlink "$ghostty_vt_src_dir/libghostty-vt.so")" != "libghostty-vt.so.1" ]]; then
        echo "install-desktop-linux: libghostty-vt symlink chain must be relative and versioned" >&2
        exit 1
    fi
    if [[ -z "$ghostty_vt_license" ]]; then
        echo "install-desktop-linux: libghostty-vt LICENSE not found" >&2
        exit 1
    fi
fi

icon=""
for candidate in \
    "$script_dir/assets/lapis-app-icon.png" \
    "$script_dir/lapis-app-icon.png" \
    "$repo_root/assets/lapis-app-icon.png" \
    "$script_dir/lapis.png" \
    "$repo_root/assets/lapis.png"; do
    if [[ -f "$candidate" ]]; then
        icon="$candidate"
        break
    fi
done
if [[ -z "$icon" ]]; then
    echo "install-desktop-linux: lapis-app-icon.png or lapis.png not found" >&2
    exit 1
fi

desktop=""
for candidate in \
    "$script_dir/assets/desktop/lapis.desktop" \
    "$script_dir/lapis.desktop" \
    "$repo_root/assets/desktop/lapis.desktop"; do
    if [[ -f "$candidate" ]]; then
        desktop="$candidate"
        break
    fi
done
if [[ -z "$desktop" ]]; then
    echo "install-desktop-linux: lapis.desktop not found" >&2
    exit 1
fi

bin_dir="${LAPIS_BIN:-$HOME/.local/bin}"
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
apps_dir="$data_home/applications"
icon_dir="$data_home/icons/hicolor/1024x1024/apps"
mkdir -p "$bin_dir" "$apps_dir" "$icon_dir"
bin_dir="$(cd "$bin_dir" && pwd)"
install -m 0755 "$binary" "$bin_dir/lapis"

if [[ -n "$lib_src" ]]; then
    install -m 0755 "$lib_src" "$bin_dir/libpdfium.so"
    mkdir -p "$bin_dir/pdfium"
    rm -rf "$bin_dir/pdfium/licenses"
    cp -R "$licenses_src" "$bin_dir/pdfium/licenses"
    install -m 0644 "$manifest_src" "$bin_dir/pdfium/pdfium-runtime.json"
fi

if [[ -n "$ghostty_vt_src_dir" ]]; then
    if [[ "$ghostty_vt_src_dir" != "$bin_dir" ]]; then
        install -m 0755 "$ghostty_vt_src_dir/libghostty-vt.so.1.1.0" "$bin_dir/libghostty-vt.so.1.1.0"
        rm -f "$bin_dir/libghostty-vt.so.1" "$bin_dir/libghostty-vt.so"
        ln -s libghostty-vt.so.1.1.0 "$bin_dir/libghostty-vt.so.1"
        ln -s libghostty-vt.so.1 "$bin_dir/libghostty-vt.so"
    fi
    if [[ "$ghostty_vt_license" != "$bin_dir/libghostty-vt-LICENSE" ]]; then
        install -m 0644 "$ghostty_vt_license" "$bin_dir/libghostty-vt-LICENSE"
    fi
fi

install -m 0644 "$icon" "$icon_dir/lapis.png"

tmp_desktop="$(mktemp "${TMPDIR:-/tmp}/lapis-desktop.XXXXXX")"
trap 'rm -f "$tmp_desktop"' EXIT
while IFS= read -r line || [[ -n "$line" ]]; do
    if [[ "$line" == Exec=* ]]; then
        printf 'Exec="%s" desktop\n' "$bin_dir/lapis"
    else
        printf '%s\n' "$line"
    fi
done < "$desktop" > "$tmp_desktop"
install -m 0644 "$tmp_desktop" "$apps_dir/lapis.desktop"
rm -f "$tmp_desktop"
trap - EXIT

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$apps_dir" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$data_home/icons/hicolor" >/dev/null 2>&1 || true
fi
echo "install-desktop-linux: installed $bin_dir/lapis and $apps_dir/lapis.desktop"
