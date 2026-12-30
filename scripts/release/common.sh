# Shared by the two commands on the disk image.
set -euo pipefail
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
cd "$(dirname "$0")/安装资源"
app="$HOME/Library/Input Methods/小秋拼音输入法.app"
id=local.leisheng.inputmethod.Xiaoqiu
source_tool=dist/xiaoqiu-source
fail() { echo "$*" >&2; exit 1; }
[[ "$(sysctl -n hw.optional.arm64 2>/dev/null)" == 1 && "$(sw_vers -productVersion | cut -d. -f1)" -ge 15 ]] || \
    fail "需要搭载 Apple 芯片、运行 macOS 15 或更高版本的 Mac。"
[[ ! -L "$app" ]] || fail "安装位置是符号链接，请先检查 $app"
if [[ -e "$app" ]]; then
    [[ "$(plutil -extract CFBundleIdentifier raw -o - "$app/Contents/Info.plist")" == "$id" ]] || \
        fail "同名应用的标识不同，未对它做改动。"
fi
codesign --verify --strict "$source_tool"
current=$("$source_tool" current)
[[ -n "$current" && "$current" != "$id.Hans" && "$current" != "$id" ]] || \
    fail "请保存正在输入的文字，切换到其他输入法后再试。"
