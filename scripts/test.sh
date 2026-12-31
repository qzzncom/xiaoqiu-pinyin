#!/bin/bash
set -euo pipefail
source "$(dirname "$0")/env.sh"
if [ ! -s dist/小秋拼音输入法.app/Contents/Resources/dict.bin ]; then
  scripts/build.sh
fi
python3 -I -B tools/lexicon/check.py
mkdir -p .cache
cargo build --release --locked --lib
xcrun swiftc -swift-version 5 -target arm64-apple-macosx15.0 -D LEARNING_BRIDGE_TEST \
    -import-objc-header macos/Xiaoqiu.h macos/SelectionLearning.swift macos/LearningHistory.swift \
    macos/tools/learning-test/main.swift "$CARGO_TARGET_DIR/release/libxiaoqiu.a" \
    -framework Accelerate -framework CoreML -lc++ -lobjc -o .cache/learning-test
.cache/learning-test
export XIAOQIU_MODEL_DIR="$PWD/assets/model"
cargo test --release --locked -- --include-ignored --nocapture --test-threads=1
