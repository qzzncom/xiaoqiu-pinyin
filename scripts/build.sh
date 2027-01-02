#!/bin/bash
set -euo pipefail
source "$(dirname "$0")/env.sh"
[ -f assets/lexicon/pinyin.tsv ] || python3 -I -B tools/lexicon/build.py
[ -f assets/model/gpt2_ane.mlmodelc/coremldata.bin ] && [ -s assets/model/gpt2_ane_aux.bin ] || { echo "请先运行 scripts/model.sh 准备模型" >&2; exit 1; }
cargo build --locked --release --lib --bin compile-dict
mkdir -p dist .cache/resources
stage=$(mktemp -d .cache/build.XXXXXX)
AP="$stage/小秋拼音输入法.app"
APP="$AP/Contents"
RES="$APP/Resources"
mkdir -p "$RES" "$APP/MacOS"
cp macos/Info.plist "$APP/"
cp -R macos/Resources/. "$RES/"
cp -R assets/model "$RES/"
cp tools/review/rerank.py "$RES/"
cp assets/lexicon/NOTICE.txt "$RES/Lexicon-NOTICE.txt"
for notice in model/NOTICE.txt model/LICENSE-GPL3.txt Lexicon-NOTICE.txt; do
  test -s "$RES/$notice" || { echo "缺少来源或许可文件 $notice" >&2; exit 1; }
done
if [ ! -f .cache/resources/dict.bin ] || [ assets/lexicon/pinyin.tsv -nt .cache/resources/dict.bin ] || [ src/dictionary.rs -nt .cache/resources/dict.bin ]; then
  "$CARGO_TARGET_DIR/release/compile-dict" assets/lexicon/pinyin.tsv .cache/resources/dict.tmp
  mv .cache/resources/dict.{tmp,bin}
fi
cp .cache/resources/dict.bin "$RES/"
FLAGS=(-swift-version 5 -target arm64-apple-macosx15.0 -O)
host=()
for src in macos/*.swift; do
    [[ "$src" == macos/LexiconManager.swift || "$src" == macos/WritingSettings.swift ]] || host+=("$src")
done
xcrun swiftc "${FLAGS[@]}" -Xlinker -S -module-name Xiaoqiu -import-objc-header macos/Xiaoqiu.h "${host[@]}" "$CARGO_TARGET_DIR/release/libxiaoqiu.a" -framework Accelerate -framework Foundation -framework CoreML -framework AppKit -framework InputMethodKit -lc++ -lobjc -o "$APP/MacOS/Xiaoqiu"
xcrun swiftc "${FLAGS[@]}" macos/tools/InputSource.swift -o dist/xiaoqiu-source
xcrun swiftc "${FLAGS[@]}" macos/tools/IMKSmoke.swift -o .cache/IMKSmoke
plutil -lint "$APP/Info.plist"
scripts/settings.sh "$APP/Helpers"
scripts/personalize.sh
ditto "dist/小秋写作训练.app" "$APP/Helpers/小秋写作训练.app"
codesign --force --sign - --identifier local.leisheng.inputmethod.Xiaoqiu "$AP"
codesign --verify --deep --strict --verbose=2 "$AP"
"$APP/MacOS/Xiaoqiu" --check-host
if [ -d dist/小秋拼音输入法.app ]; then
  mv dist/小秋拼音输入法.app "$(mktemp -d)/previous.bundle"
fi
mv "$AP" dist/
du -sh dist/小秋拼音输入法.app
rmdir "$stage"
