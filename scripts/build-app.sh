#!/bin/sh
# Builds the Mac app without the paths of this machine in it.
set -eu
cd "$(dirname "$0")/.."
repo=$(pwd -P)
export RUSTFLAGS="--remap-path-prefix=$repo=/tether --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=${RUSTUP_HOME:-$HOME/.rustup}=/rustup --remap-path-prefix=$HOME=/home"
exec npx tauri build --bundles app "$@"
