#!/bin/bash
set -euo pipefail
source "$(dirname "$0")/安装资源/scripts/common.sh"
if [[ ! -d "$app" ]]; then
    echo "当前用户的输入法目录里没有小秋拼音输入法。"
    exit 0
fi
echo "将停用小秋拼音输入法，并把以下应用移到废纸篓。个人模型、个人词库、选词记录和设置都会保留。"
echo "$app"
read -r -p "确认卸载？[y/N] " answer
[[ "$answer" == y || "$answer" == Y ]] || { echo "已取消。"; exit 0; }
"$source_tool" disable
for pid in $(pgrep -x -u "$(id -u)" Xiaoqiu || true); do
    if [[ "$(ps -p "$pid" -o comm=)" == "$app/Contents/MacOS/Xiaoqiu" ]]; then
        kill -TERM "$pid" || true
    fi
done
# Ask macOS to move this exact bundle to the user's Trash.
osascript -l JavaScript - "$app" <<'JXA'
ObjC.import('Foundation')
function run(argv) {
    const error = Ref()
    const url = $.NSURL.fileURLWithPath(argv[0])
    if (!$.NSFileManager.defaultManager.trashItemAtURLResultingItemURLError(url, null, error)) {
        throw Error(ObjC.unwrap(error[0].localizedDescription))
    }
}
JXA
echo "输入法已移到废纸篓。若你另存过「小秋拼音设置.app」，可以自行移除。"
