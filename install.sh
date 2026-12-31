#!/bin/sh
# Installs the newest CastUnion release for you alone, without a package and without sudo:
#   curl -fsSL https://raw.githubusercontent.com/Lolig4/castunion/main/install.sh | sh
# It downloads the program, checks its checksum and puts it in ~/.local/bin.
set -eu

FROM="https://github.com/Lolig4/castunion/releases/latest/download"

say() { printf '%s\n' "$*"; }
fail() { say "castunion: $*" >&2; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

main() {
    have curl || fail "curl is missing"
    have tar || fail "tar is missing"
    case "$(uname -s)-$(uname -m)" in
        Linux-x86_64) file=castunion-linux-x86_64.tar.gz ;;
        Linux-aarch64) file=castunion-linux-aarch64.tar.gz ;;
        Darwin-arm64) file=castunion-macos-aarch64.tar.gz ;;
        MINGW* | MSYS* | CYGWIN*) fail "on Windows, download and run $FROM/castunion-install-windows-x86_64.exe" ;;
        *) fail "there is no ready-made castunion for $(uname -s) on $(uname -m): build it yourself, see README.md" ;;
    esac

    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT INT TERM

    curl -fsSL "$FROM/castunion-SHA256SUMS.txt" -o "$tmp/sums" || fail "cannot reach the newest release"
    sum=$(grep -E "[ *]$file\$" "$tmp/sums" | cut -d ' ' -f 1)
    [ -n "$sum" ] || fail "the newest release has no $file yet (macOS comes a while after the others)"

    say "Downloading $file"
    curl -fL --progress-bar "$FROM/$file" -o "$tmp/$file"
    if have sha256sum; then got=$(sha256sum "$tmp/$file"); else got=$(shasum -a 256 "$tmp/$file"); fi
    [ "${got%% *}" = "$sum" ] || fail "the download has the wrong checksum, so nothing was installed"

    tar -xzf "$tmp/$file" -C "$tmp"
    dest="$HOME/.local/bin"
    mkdir -p "$dest"
    rm -f "$dest/castunion"
    cp "$tmp/castunion/castunion" "$dest/castunion"
    say "castunion is in $dest. If it is on your PATH, type: castunion"
    case ":$PATH:" in *":$dest:"*) ;; *) say "Add $dest to your PATH to run it by name." ;; esac
}

main "$@"
