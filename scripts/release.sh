#!/bin/bash
# Package the already-built apps. No install, downloads or extra signing here.
set -euo pipefail
cd "$(dirname "$0")/.."

fail() { echo "$*" >&2; exit 1; }
read_key() { plutil -extract "$2" raw -o - "$1/Contents/Info.plist"; }

ime="dist/小秋拼音输入法.app"
settings="dist/小秋拼音设置.app"
id=local.leisheng.inputmethod.Xiaoqiu
[[ -d "$ime" && -d "$settings" && -x dist/xiaoqiu-source ]] || fail "请先运行 scripts/build.sh。"
version=$(read_key "$ime" CFBundleShortVersionString)
build=$(read_key "$ime" CFBundleVersion)
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && "$build" =~ ^[0-9]+$ ]] || fail "版本号无效。"
[[ "$(read_key "$ime" CFBundleIdentifier)" == "$id" ]] || fail "输入法标识不符。"
[[ "$(read_key "$settings" CFBundleIdentifier)" == local.leisheng.XiaoqiuSettings ]] || fail "设置应用标识不符。"
[[ "$(read_key "$settings" CFBundleShortVersionString)" == "$version" && \
   "$(read_key "$settings" CFBundleVersion)" == "$build" ]] || fail "两个应用版本不一致，请重新构建。"
if [[ -f macos/Info.plist ]]; then
    [[ "$(plutil -extract CFBundleShortVersionString raw -o - macos/Info.plist)" == "$version" && \
       "$(plutil -extract CFBundleVersion raw -o - macos/Info.plist)" == "$build" ]] || fail "dist 中的版本与源码不一致。"
fi
for notice in LICENSE THIRD_PARTY_NOTICES.md "$ime/Contents/Resources/"{Lexicon-NOTICE.txt,model/NOTICE.txt,model/LICENSE-GPL3.txt}; do
    [[ -s "$notice" ]] || fail "缺少许可或署名文件 $notice"
done
[[ -d licenses && -n "$(find licenses -type f -size +0c -print -quit)" ]] || fail "缺少第三方许可目录 licenses/。"

name="Xiaoqiu-Pinyin-$version-arm64.dmg"
stage=$(mktemp -d "$PWD/dist/.release.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
trap 'exit 1' HUP INT TERM
root="$stage/volume"
payload="$root/安装资源"
mkdir -p "$payload"/{scripts,dist}
copy_item() { ditto --norsrc --noextattr --noacl "$1" "$2"; }
copy_item "$ime" "$payload/$ime"
copy_item "$settings" "$root/小秋拼音设置.app"
copy_item dist/xiaoqiu-source "$payload/dist/xiaoqiu-source"
copy_item licenses "$root/licenses"
cp LICENSE THIRD_PARTY_NOTICES.md "$root/"
cp docs/QWEN3.md "$root/Qwen3 自行下载与设置.md"
cp scripts/install.sh scripts/release/common.sh "$payload/scripts/"
cp scripts/release/{安装小秋拼音,卸载小秋拼音}.command "$root/"
chmod 755 "$root"/*.command "$payload/scripts/install.sh"
for script in "$root"/*.command "$payload/scripts/"*.sh; do
    /bin/bash -n "$script"
done
sed "s/@VERSION@/$version/g" scripts/release/使用说明.txt > "$root/使用说明.txt"

# Check the actual payload, including all embedded management tools.
app="$payload/$ime"
prefs="$root/小秋拼音设置.app"
helper="$app/Contents/Helpers/小秋词库管理.app"
writing="$app/Contents/Helpers/小秋写作训练.app"
for bundle in "$app" "$prefs" "$helper" "$writing" "$payload/dist/xiaoqiu-source"; do
    codesign --verify --strict --deep "$bundle"
done
for executable in "$app/Contents/MacOS/Xiaoqiu" "$payload/dist/xiaoqiu-source" \
                  "$writing/Contents/"{MacOS/XiaoqiuPersonalize,Helpers/personalize} \
                  "$prefs/Contents/"{MacOS/XiaoqiuSettings,Helpers/lexicon,Helpers/personalize} \
                  "$helper/Contents/"{MacOS/XiaoqiuSettings,Helpers/lexicon,Helpers/personalize}; do
    [[ -x "$executable" ]] && xcrun lipo -verify_arch arm64 "$executable" || fail "缺少 arm64 可执行文件 $executable"
    if LC_ALL=C grep -aEq '/Users/|/Volumes/|/var/folders/|/private/tmp/' "$executable"; then
        fail "检测到本机路径，请检查构建选项再发布。"
    fi
done
hdiutil create -quiet -srcfolder "$root" -volname "小秋拼音输入法 $version" -fs HFS+ -format UDZO "$stage/$name"
hdiutil verify -quiet "$stage/$name"
(cd "$stage"; shasum -a 256 "$name" > "$name.sha256")
mv "$stage/$name" "$stage/$name.sha256" dist/
(cd dist; shasum -a 256 -c "$name.sha256")
echo "已生成 dist/$name 和 dist/$name.sha256"
