#!/bin/bash
set -euo pipefail
source "$(dirname "$0")/env.sh"
if [ ! -s dist/小秋拼音输入法.app/Contents/Resources/dict.bin ]; then
  scripts/build.sh
fi
python3 -I -B tools/lexicon/check.py
export XIAOQIU_MODEL_DIR="$PWD/assets/model"
cargo test --release --locked -- --include-ignored --nocapture --test-threads=1
