#!/bin/bash
set -euo pipefail
source "$(dirname "$0")/安装资源/scripts/common.sh"
if [[ -d "$app" ]] && diff -qr "dist/小秋拼音输入法.app" "$app" >/dev/null; then
    # Re-enable an identical installation without making another backup.
    codesign --verify --deep --strict "$app"
    "$source_tool" register "$app"
    "$source_tool" enable
else
    /bin/bash scripts/install.sh
fi
echo "小秋拼音输入法已安装。请在菜单栏的输入法列表中选择「小秋拼音输入法」。"
echo "如果列表中没有小秋，请退出登录后重新登录。"
