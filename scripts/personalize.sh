#!/bin/bash
set -euo pipefail
source "$(dirname "$0")/env.sh"
cargo build --release --locked --bin personalize
mkdir -p .cache dist
stage=$(mktemp -d .cache/personalize.XXXXXX)
app="$stage/小秋写作训练.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$app/Contents/Helpers"
cp "$CARGO_TARGET_DIR/release/personalize" "$app/Contents/Helpers/"
codesign --force --sign - --identifier local.leisheng.XiaoqiuPersonalizeTool "$app/Contents/Helpers/personalize"
cp macos/Resources/Xiaoqiu.icns "$app/Contents/Resources/"
xcrun swiftc -swift-version 5 -target arm64-apple-macosx15.0 -O -module-name XiaoqiuPersonalize \
    macos/WritingSettings.swift macos/tools/personalize/main.swift -o "$app/Contents/MacOS/XiaoqiuPersonalize"
version=$(plutil -extract CFBundleShortVersionString raw -o - macos/Info.plist)
build=$(plutil -extract CFBundleVersion raw -o - macos/Info.plist)
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
    <key>CFBundleDevelopmentRegion</key><string>zh-Hans</string>
    <key>CFBundleName</key><string>小秋写作训练</string>
    <key>CFBundleDisplayName</key><string>小秋写作训练</string>
    <key>CFBundleExecutable</key><string>XiaoqiuPersonalize</string>
    <key>CFBundleIconFile</key><string>Xiaoqiu.icns</string>
    <key>CFBundleIdentifier</key><string>local.leisheng.XiaoqiuPersonalize</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$build</string>
    <key>LSMinimumSystemVersion</key><string>15.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>NSPrincipalClass</key><string>NSApplication</string>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
if [ -d dist/小秋写作训练.app ]; then
    mv dist/小秋写作训练.app "$(mktemp -d)/previous-personalize.bundle"
fi
mv "$app" dist/
rmdir "$stage"
du -sh dist/小秋写作训练.app
