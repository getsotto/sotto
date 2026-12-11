#!/bin/sh
# Sotto installer: download the latest release for this machine, verify its checksum (and its
# Sigstore signature when `cosign` and a bundle are available), and install the `sotto` binary.
#
#   curl -fsSL https://raw.githubusercontent.com/getsotto/sotto/main/install.sh | sh
#
# Options (environment variables):
#   SOTTO_INSTALL_DIR  install directory        (default: ~/.local/bin)
#   SOTTO_VERSION      tag to install, e.g. v0.1.0  (default: latest release)
#   SOTTO_ARCHIVE_SHA256  expected archive digest (64 lowercase hexadecimal characters)
#   SOTTO_REQUIRE_SIGNATURE=1  require successful Sigstore verification
#
# The script is POSIX sh, does nothing as root, and touches only the install directory.

set -eu

REPO="getsotto/sotto"
INSTALL_DIR="${SOTTO_INSTALL_DIR:-$HOME/.local/bin}"

say() { printf '%s\n' "$*" >&2; }
fail() {
    say "error: $*"
    exit 1
}

# --- pick the release target for this machine ---------------------------------------------------
os="$(uname -s)"
arch="$(uname -m)"
case "$os/$arch" in
Darwin/arm64) target="aarch64-apple-darwin" ;;
Darwin/x86_64) target="x86_64-apple-darwin" ;;
Linux/x86_64) target="x86_64-unknown-linux-gnu" ;;
Linux/aarch64) target="aarch64-unknown-linux-gnu" ;;
*) fail "no prebuilt binary for $os/$arch - build from source: cargo build --release -p sotto-cli" ;;
esac

# --- resolve the version -------------------------------------------------------------------------
version="${SOTTO_VERSION:-}"
if [ -z "$version" ]; then
    version="$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" |
        grep '"tag_name"' | head -n1 | cut -d'"' -f4)"
    [ -n "$version" ] || fail "could not determine the latest release (set SOTTO_VERSION=vX.Y.Z)"
fi

asset="sotto-$version-$target.tar.gz"
base="https://github.com/$REPO/releases/download/$version"
say "installing sotto $version ($target)"

# --- download + verify ---------------------------------------------------------------------------
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
curl -fsSL -o "$tmp/$asset" "$base/$asset" || fail "download failed: $base/$asset"
curl -fsSL -o "$tmp/SHA256SUMS" "$base/SHA256SUMS" || fail "download failed: $base/SHA256SUMS"

(
    cd "$tmp"
    grep " $asset\$" SHA256SUMS >asset.sum || fail "$asset is not listed in SHA256SUMS"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum -c asset.sum >/dev/null
    else
        shasum -a 256 -c asset.sum >/dev/null
    fi
) || fail "checksum verification FAILED - refusing to install"
say "checksum verified"

if [ "${SOTTO_ARCHIVE_SHA256+x}" = x ]; then
    case "$SOTTO_ARCHIVE_SHA256" in
        *[!0123456789abcdef]*) fail "SOTTO_ARCHIVE_SHA256 must be 64 lowercase hexadecimal characters" ;;
    esac
    [ "${#SOTTO_ARCHIVE_SHA256}" -eq 64 ] ||
        fail "SOTTO_ARCHIVE_SHA256 must be 64 lowercase hexadecimal characters"

    if command -v sha256sum >/dev/null 2>&1; then
        archive_digest="$(sha256sum < "$tmp/$asset")" || fail "could not hash the release archive"
    else
        archive_digest="$(shasum -a 256 < "$tmp/$asset")" || fail "could not hash the release archive"
    fi
    [ "${archive_digest%% *}" = "$SOTTO_ARCHIVE_SHA256" ] ||
        fail "SOTTO_ARCHIVE_SHA256 does not match the release archive - refusing to install"
fi

# Signature check: keyless Sigstore signatures bind the artefact to the release workflow's
# identity for the selected tag. Strict mode requires both cosign and the bundle.
if command -v cosign >/dev/null 2>&1; then
    if curl -fsSL -o "$tmp/$asset.sigstore.json" "$base/$asset.sigstore.json"; then
        cosign verify-blob \
            --bundle "$tmp/$asset.sigstore.json" \
            --certificate-identity "https://github.com/$REPO/.github/workflows/release.yml@refs/tags/$version" \
            --certificate-oidc-issuer https://token.actions.githubusercontent.com \
            "$tmp/$asset" >/dev/null 2>&1 || fail "Sigstore verification FAILED - refusing to install"
        say "signature verified (Sigstore)"
    elif [ "${SOTTO_REQUIRE_SIGNATURE:-}" = 1 ]; then
        fail "could not download the Sigstore signature bundle - refusing to install"
    else
        say "note: no signature bundle found for this release; checksum-only install"
    fi
elif [ "${SOTTO_REQUIRE_SIGNATURE:-}" = 1 ]; then
    fail "cosign is required for Sigstore verification - refusing to install"
else
    say "note: cosign not installed; skipping signature verification (see SECURITY.md)"
fi

# --- install -------------------------------------------------------------------------------------
tar -xzf "$tmp/$asset" -C "$tmp"
mkdir -p "$INSTALL_DIR"
install -m 755 "$tmp/sotto-$version-$target/sotto" "$INSTALL_DIR/sotto"

say "installed $INSTALL_DIR/sotto"
start_hint="get started: sotto init"
case ":$PATH:" in
*":$INSTALL_DIR:"*)
    resolved="$(command -v sotto || :)"
    if [ -n "$resolved" ] && [ ! "$resolved" -ef "$INSTALL_DIR/sotto" ]; then
        say "note: sotto currently resolves to $resolved"
        say "      move $INSTALL_DIR earlier on your PATH or use the newly installed binary directly."
        start_hint="get started: run the newly installed binary with init"
    fi
    ;;
*) say "note: $INSTALL_DIR is not on your PATH - add: export PATH=\"$INSTALL_DIR:\$PATH\"" ;;
esac

# --- install shell completions -------------------------------------------------------------------
comp_src="$tmp/sotto-$version-$target/completions"
installed_comps=""

if [ -d "$HOME/.local/share/bash-completion/completions" ] && [ -f "$comp_src/sotto.bash" ]; then
    cp "$comp_src/sotto.bash" "$HOME/.local/share/bash-completion/completions/sotto"
    installed_comps="$installed_comps bash"
fi

if [ -d "$HOME/.zfunc" ] && [ -f "$comp_src/sotto.zsh" ]; then
    cp "$comp_src/sotto.zsh" "$HOME/.zfunc/_sotto"
    installed_comps="$installed_comps zsh"
fi

case "${XDG_CONFIG_HOME:-}" in
/*) fish_comp_dir="$XDG_CONFIG_HOME/fish/completions" ;;
*) fish_comp_dir="$HOME/.config/fish/completions" ;;
esac

if [ -d "$fish_comp_dir" ] && [ -f "$comp_src/sotto.fish" ]; then
    cp "$comp_src/sotto.fish" "$fish_comp_dir/sotto.fish"
    installed_comps="$installed_comps fish"
fi

if [ -n "$installed_comps" ]; then
    say "installed shell completions for:$installed_comps"
else
    say "shell completions: run 'sotto completions bash' to print the script to standard output."
    say "Use zsh or fish in place of bash for those shells."
fi

say "$start_hint"
