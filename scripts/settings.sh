#!/bin/bash
set -euo pipefail
source "$(dirname "$0")/env.sh"
cargo build --locked --release --bin lexicon --bin personalize
mkdir -p .cache dist
stage=$(mktemp -d .cache/settings.XXXXXX)
app="$stage/小秋拼音设置.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
mkdir -p "$app/Contents/Helpers"
cp "$CARGO_TARGET_DIR/release/lexicon" "$app/Contents/Helpers/"
codesign --force --sign - --identifier local.leisheng.XiaoqiuLexiconTool "$app/Contents/Helpers/lexicon"
cp "$CARGO_TARGET_DIR/release/personalize" "$app/Contents/Helpers/"
codesign --force --sign - --identifier local.leisheng.XiaoqiuPersonalizeTool "$app/Contents/Helpers/personalize"
cp macos/Resources/Xiaoqiu.icns "$app/Contents/Resources/"
mkdir -p "$app/Contents/Resources/model"
cp assets/model/NOTICE.txt assets/model/LICENSE-GPL3.txt "$app/Contents/Resources/model/"
cp assets/lexicon/NOTICE.txt "$app/Contents/Resources/Lexicon-NOTICE.txt"
xcrun swiftc -swift-version 5 -target arm64-apple-macosx15.0 -O -module-name XiaoqiuSettings \
    macos/Credits.swift macos/ReviewSettings.swift macos/LearningHistory.swift macos/LearningSettings.swift \
    macos/LexiconManager.swift macos/WritingSettings.swift macos/tools/settings/main.swift -o "$app/Contents/MacOS/XiaoqiuSettings"
version=$(plutil -extract CFBundleShortVersionString raw -o - macos/Info.plist)
build=$(plutil -extract CFBundleVersion raw -o - macos/Info.plist)
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
    <key>CFBundleDevelopmentRegion</key><string>zh-Hans</string>
    <key>CFBundleName</key><string>小秋拼音设置</string>
    <key>CFBundleDisplayName</key><string>小秋拼音设置</string>
    <key>CFBundleExecutable</key><string>XiaoqiuSettings</string>
    <key>CFBundleIconFile</key><string>Xiaoqiu.icns</string>
    <key>CFBundleIdentifier</key><string>local.leisheng.XiaoqiuSettings</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$build</string>
    <key>LSMinimumSystemVersion</key><string>15.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSPrincipalClass</key><string>NSApplication</string>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
if [ -n "${1:-}" ]; then
    # Keep IMK free to accept keystrokes while editing Chinese words.
    nested="$1/小秋词库管理.app"
    mkdir -p "$1"
    ditto "$app" "$nested"
    plutil -replace CFBundleIdentifier -string local.leisheng.inputmethod.Xiaoqiu.Lexicon "$nested/Contents/Info.plist"
    plutil -replace CFBundleName -string 小秋词库管理 "$nested/Contents/Info.plist"
    plutil -replace CFBundleDisplayName -string 小秋词库管理 "$nested/Contents/Info.plist"
    codesign --force --sign - "$nested"
    codesign --verify --deep --strict "$nested"
fi
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
if [ -d dist/小秋拼音设置.app ]; then
    mv dist/小秋拼音设置.app "$(mktemp -d)/previous-settings.bundle"
fi
mv "$app" dist/
rmdir "$stage"
du -sh dist/小秋拼音设置.app
