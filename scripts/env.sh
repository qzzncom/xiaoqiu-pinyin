#!/bin/bash
set -eu
cd "$(dirname "${BASH_SOURCE[0]}")/.."
if [ "$(uname -s)" != Darwin ] || [ "$(uname -m)" != arm64 ]; then
  echo "请在 Apple 芯片 Mac 的原生 arm64 终端中构建小秋。" >&2
  exit 1
fi
if ! command -v cargo >/dev/null || ! command -v rustc >/dev/null; then
  export PATH="$PWD/.cache/rust-toolchain/bin:$HOME/.cargo/bin:$PATH"
fi
if ! command -v cargo >/dev/null || ! command -v rustc >/dev/null; then
  echo "请先安装 Apple 芯片版 Rust 和 Cargo。" >&2
  exit 1
fi
export CARGO_HOME="${XIAOQIU_CARGO_HOME:-${CARGO_HOME:-$PWD/.cache/cargo}}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
export MACOSX_DEPLOYMENT_TARGET=15.0
# Avoid embedding the build user's home and workspace in published binaries.
if [[ -z "${CARGO_ENCODED_RUSTFLAGS:-}" && -z "${RUSTFLAGS:-}" ]]; then
  export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$PWD=."$'\x1f'"--remap-path-prefix=$CARGO_HOME=/cargo"$'\x1f'"--remap-path-prefix=$(rustc --print sysroot)=/rust"
fi
rust_lib="$(rustc --print sysroot)/lib"
if [ -f "$rust_lib/libLLVM.dylib" ]; then
  export DYLD_LIBRARY_PATH="$rust_lib${DYLD_LIBRARY_PATH:+:$DYLD_LIBRARY_PATH}"
fi
