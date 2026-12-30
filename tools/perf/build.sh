#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
name=${1:-current}
[[ "$name" =~ ^[A-Za-z0-9_-]+$ ]] || exit 2
out="$PWD/.cache/typing-perf"
mkdir -p "$out/bin"
stage=$(mktemp -d "$out/build.XXXXXX")
trap 'rm -rf "$stage"' EXIT

# Keep the benchmark target out of the app's Cargo.toml and production build.
mkdir -p "$stage"/{macos,tools/perf}
cp Cargo.toml Cargo.lock build.rs "$stage/"
cp -R src "$stage/"
cp macos/ModelBridge.mm "$stage/macos/"
cp tools/perf/typing.rs "$stage/tools/perf/"
printf '\n[[bin]]\nname = "typing"\npath = "tools/perf/typing.rs"\n' >> "$stage/Cargo.toml"
export CARGO_TARGET_DIR="$out/target"
# env.sh derives the project root from the invoking script's path.
bash -c 'source scripts/env.sh; cargo build --release --locked --manifest-path "$1" --bin typing' \
    scripts/env.sh "$stage/Cargo.toml"
cp "$CARGO_TARGET_DIR/release/typing" "$stage/executable"
xcrun clang -O2 -Wall tools/perf/monitor.c -o "$stage/monitor"
(cd "$stage"; shasum -a 256 src/*.rs macos/*.mm Cargo.* build.rs tools/perf/typing.rs) > "$out/bin/$name.sha256"
mv "$stage/executable" "$out/bin/$name"
mv "$stage/monitor" "$out/monitor"
