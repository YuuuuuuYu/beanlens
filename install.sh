#!/bin/sh
# Installs or updates beanlens for the current macOS or Linux user. No sudo needed.
#
#   curl -fsSL https://raw.githubusercontent.com/YuuuuuuYu/beanlens/main/install.sh | sh
#
# It downloads the release from GitHub and checks it against the published SHA-256 list.
# macOS: /Applications/beanlens.app (or ~/Applications)
# Linux: ~/.local/opt/beanlens, ~/.local/bin/beanlens and a menu entry
#
# Options (environment variables):
#   BEANLENS_VERSION    install this version, e.g. v0.3.0
#   BEANLENS_FILE       install this .dmg or .tar.gz instead of downloading one
#   BEANLENS_NO_LAUNCH  do not open the app when done
set -eu

main() {
    repo=YuuuuuuYu/beanlens
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    case "$(uname -s)" in
        Darwin)
            # Rosetta reports x86_64 on Apple silicon.
            if [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = 1 ]; then want=macos-arm64.dmg; else want=macos-x64.dmg; fi
            ;;
        Linux)
            [ "$(uname -m)" = x86_64 ] || fail "only 64-bit x86 Linux builds are published. See README to build from source."
            want=linux-x64.tar.gz
            ;;
        *) fail "use install.ps1 on Windows" ;;
    esac
    if pgrep -x beanlens-app >/dev/null 2>&1; then fail "beanlens is running. Close it and run this again."; fi

    file=${BEANLENS_FILE:-}
    if [ -z "$file" ]; then
        list=$(curl -fsSL "https://api.github.com/repos/$repo/releases?per_page=20" | grep -o '"browser_download_url": *"[^"]*"' | cut -d'"' -f4)
        url=$(printf '%s\n' "$list" | grep "/${BEANLENS_VERSION:-v[^/]*}/[^/]*-$want\$" | head -1)
        [ -n "$url" ] || fail "no matching release was found"
        name=${url##*/}
        file=$tmp/$name
        echo "Downloading $name"
        curl -fsSL -o "$file" "$url"
        curl -fsSL -o "$tmp/SHA256SUMS" "${url%/*}/SHA256SUMS"
        good=$(awk -v n="$name" '{ sub(/^\*/, "", $2) } $2 == n { print $1 }' "$tmp/SHA256SUMS")
        have=$(if command -v sha256sum >/dev/null; then sha256sum "$file"; else shasum -a 256 "$file"; fi | cut -d' ' -f1)
        [ -n "$good" ] && [ "$good" = "$have" ] || fail "the download does not match its published checksum. Nothing was installed."
    fi

    if [ "$want" = linux-x64.tar.gz ]; then linux; else mac; fi
}

fail() {
    echo "beanlens: $1" >&2
    exit 1
}

mac() {
    apps=/Applications
    [ -w "$apps" ] || { apps=$HOME/Applications; mkdir -p "$apps"; }
    hdiutil attach "$file" -mountpoint "$tmp/dmg" -nobrowse -quiet
    ditto "$tmp/dmg/beanlens.app" "$tmp/beanlens.app" || { hdiutil detach "$tmp/dmg" -quiet; fail "could not copy the app"; }
    hdiutil detach "$tmp/dmg" -quiet
    codesign --verify --deep --strict "$tmp/beanlens.app" || fail "the app is damaged"
    rm -rf "$apps/beanlens.app"
    mv "$tmp/beanlens.app" "$apps/beanlens.app"
    echo "beanlens is installed in $apps."
    [ -n "${BEANLENS_NO_LAUNCH:-}" ] || open "$apps/beanlens.app"
}

linux() {
    dir=$HOME/.local/opt/beanlens
    bin=$HOME/.local/bin
    data=${XDG_DATA_HOME:-$HOME/.local/share}
    mkdir -p "$tmp/files" "$bin" "$HOME/.local/opt" "$data/applications" "$data/icons/hicolor/256x256/apps"
    tar -xzf "$file" -C "$tmp/files" --strip-components=1
    [ -x "$tmp/files/beanlens-app" ] || fail "beanlens-app is missing from the archive"
    # Never clear a folder that this script did not make.
    if [ -e "$dir" ] && [ ! -e "$dir/beanlens-app" ]; then fail "$dir exists and is not a beanlens folder"; fi
    rm -rf "$dir"
    mv "$tmp/files" "$dir"
    ln -sf "$dir/beanlens" "$bin/beanlens"
    ln -sf "$dir/beanlens-app" "$bin/beanlens-app"
    [ ! -f "$dir/beanlens.png" ] || cp "$dir/beanlens.png" "$data/icons/hicolor/256x256/apps/beanlens.png"
    cat > "$data/applications/beanlens.desktop" <<END
[Desktop Entry]
Type=Application
Name=beanlens
Comment=Review Spring code by API, service, repository and table
Exec="$dir/beanlens-app" %f
Icon=beanlens
Categories=Development;IDE;
StartupWMClass=beanlens
END
    echo "beanlens is installed in $dir."
    case ":$PATH:" in *":$bin:"*) ;; *) echo "Add $bin to PATH to use the beanlens command." ;; esac
    if [ -z "${BEANLENS_NO_LAUNCH:-}" ] && [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
        nohup "$dir/beanlens-app" >/dev/null 2>&1 &
    fi
}

main
