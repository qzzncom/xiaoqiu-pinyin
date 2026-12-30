#!/bin/bash
set -eu
cd "$(dirname "$0")/.."
AP="$HOME/Library/Input Methods/小秋拼音输入法.app"
mkdir -p "$HOME/Library/Input Methods"
codesign --verify --deep --strict dist/小秋拼音输入法.app
if [ -e "$AP" ]; then
  test "$(plutil -extract CFBundleIdentifier raw -o - "$AP/Contents/Info.plist")" = local.leisheng.inputmethod.Xiaoqiu
  if [ "$(dist/xiaoqiu-source current)" = local.leisheng.inputmethod.Xiaoqiu.Hans ]; then
    echo "请先切到其他输入法，避免更新时中断未提交的文字。" >&2; exit 1
  fi
  pkill -u "$(id -u)" -f "^$AP/Contents/MacOS/Xiaoqiu($| )" || true
  backup=$(mktemp -d)
  mv "$AP" "$backup/小秋拼音输入法.app"
  echo "原版本备份于 $backup"
fi
ditto dist/小秋拼音输入法.app "$AP"
codesign --verify --deep --strict "$AP"
dist/xiaoqiu-source register "$AP"
dist/xiaoqiu-source enable
dist/xiaoqiu-source status
