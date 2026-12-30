#!/bin/bash
# Recreate both runtime assets from the pinned release. Never invoked by the IME.
set -euo pipefail
cd "$(dirname "$0")/.."
if ! xcrun --find coremlcompiler >/dev/null 2>&1; then
  echo "模型转换需要完整的 Xcode，请确认 xcrun --find coremlcompiler 可用。" >&2
  exit 1
fi
py="${XIAOQIU_PYTHON:-}"
if [ -z "$py" ]; then
  py=python3
  for candidate in .venv/bin/python .cache/model-python/bin/python; do
    if [ -x "$candidate" ]; then py="$candidate"; break; fi
  done
fi
# Resolve relative paths before entering the download directory. Keep the
# virtual environment's interpreter path, even when it is a symlink.
if ! py=$("$py" -B -c 'import sys, torch, coremltools, numpy; print(sys.executable)'); then
  echo "请先安装 torch、coremltools 和 numpy，可用 XIAOQIU_PYTHON 指定 Python 解释器。" >&2
  exit 1
fi
mkdir -p .cache/model assets/model
cd .cache/model
fetch_checked() {
  local hash="$1" url="$2" file="$3"
  if ! echo "$hash  $file" | shasum -a 256 -c - >/dev/null 2>&1; then
    curl --retry 2 -fLsS "$url" -o "$file.tmp"
    echo "$hash  $file.tmp" | shasum -a 256 -c -
    mv "$file.tmp" "$file"
  fi
}
fetch_checked b72e0c8728e05454677373c700aba7860c8595c589d73b39683e3de2671708e3 \
  https://github.com/nova-ime/nova-model/releases/download/v1/gpt2.gguf gpt2.gguf
fetch_checked a4e108ac93bcf1ee4a05f893160d90811deb2c2fb35539565c3f9d4b6bd4dfb3 \
  https://raw.githubusercontent.com/nova-ime/nova-macos/1fd649233ccd855f848877092db58dd09ff3b230/nova-lm/tools/gguf_to_coreml.py gguf_to_coreml.py
OMP_NUM_THREADS=4 "$py" -B gguf_to_coreml.py --gguf "$PWD/gpt2.gguf" --out-dir "$PWD"
test -s gpt2_ane.mlmodelc/coremldata.bin && test -s gpt2_ane_aux.bin
rm -rf ../../assets/model/gpt2_ane.mlmodelc
cp -R gpt2_ane.mlmodelc gpt2_ane_aux.bin ../../assets/model/
