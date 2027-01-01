#!/usr/bin/env bash
# Builds the four programs in a container of Debian 12, so that they start with its libraries and
# newer ones, and leaves them in dist/linux-x64 for package-linux.ps1 and package-deb.ps1.
# linux-cross.ps1 does the same on Windows. Needs Docker and the stable toolchain of rustup.
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-}" in
    debug) flags=() ;;
    release) flags=(--release) ;;
    *) echo 'Expected debug or release' >&2; exit 2 ;;
esac
docker build -q -t sanukite-linux - > /dev/null <<'IMAGE'
FROM debian:12
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    build-essential ca-certificates git libclang-dev libgtk-4-dev libgtksourceview-5-dev pkg-config
IMAGE
# Apart from target, whose programs are linked to the libraries of this computer.
work="$PWD/.tools/linux-container"
out="$PWD/dist/linux-x64"
rustup="${RUSTUP_HOME:-$HOME/.rustup}"
cargo="${CARGO_HOME:-$HOME/.cargo}"
mkdir -p "$work" "$out"
echo incomplete > "$out/.cargo-profile"
build() {
    docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:$PWD" -w "$PWD" -v "$rustup:$rustup" -v "$cargo:$cargo" \
        -e HOME="$work" -e RUSTUP_HOME="$rustup" -e CARGO_HOME="$cargo" -e RUSTUP_TOOLCHAIN=stable \
        -e PATH="$cargo/bin:/usr/bin:/bin" -e CARGO_INCREMENTAL=0 -e CARGO_BUILD_JOBS \
        -e CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-1}" \
        -e RUSTFLAGS="--remap-path-prefix=$PWD=." sanukite-linux cargo build --locked "${flags[@]}" "$@"
}
build --target-dir "$work/workspace" -p sanukite-server --bin sanukite-server
build --target-dir "$work/workspace" -p sanukite --bin sanukite --bin sanukite-plugin
build --target-dir "$work/gtk" --manifest-path apps/linux/Cargo.toml
install -m 755 "$work/workspace/$1"/{sanukite,sanukite-plugin,sanukite-server} "$work/gtk/$1/sanukite-desktop" "$out"
echo "$1" > "$out/.cargo-profile"
