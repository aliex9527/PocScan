#!/usr/bin/env bash
# 把两个架构的可执行文件合成通用二进制，组装成 PocScan.app，并打成 zip。
# 只在 macOS 上运行（CI 里由 .github/workflows/macos.yml 调用）。
set -euo pipefail
# runner 上若 locale 不是 UTF-8，bash 会把变量名后面紧跟的多字节字符当成名字的一部分
export LANG=en_US.UTF-8
export LC_ALL=en_US.UTF-8

APP_NAME="PocScan"
BUNDLE_ID="com.aliex9527.pocscan"
# Cargo.toml 是 CRLF 存进仓库的，sed 会把 \r 一起带出来，必须剔掉
VERSION="$(sed -n 's/^version = "\(.*\)".*/\1/p' Cargo.toml | tr -d '\r' | head -1)"
DIST="dist"
BUNDLE="$DIST/$APP_NAME.app"
ARM="target/aarch64-apple-darwin/release/$APP_NAME"
X64="target/x86_64-apple-darwin/release/$APP_NAME"

rm -rf "$DIST" build
echo "version=[${VERSION}]"
mkdir -p "$BUNDLE/Contents/MacOS" "$BUNDLE/Contents/Resources" build/icon.iconset

echo "== lipo: version ${VERSION} =="
lipo -create "$ARM" "$X64" -output "$BUNDLE/Contents/MacOS/$APP_NAME"
chmod +x "$BUNDLE/Contents/MacOS/$APP_NAME"
lipo -info "$BUNDLE/Contents/MacOS/$APP_NAME"
file "$BUNDLE/Contents/MacOS/$APP_NAME"

echo "== 从 ico 里取出最大的 PNG 当图标源 =="
python3 - <<'PY'
import pathlib
import struct

data = pathlib.Path("assets/app_icon.ico").read_bytes()
_, _, count = struct.unpack_from("<HHH", data, 0)
best = None
for i in range(count):
    w, h, _c, _r, _p, _b, size, off = struct.unpack_from("<BBBBHHII", data, 6 + 16 * i)
    blob = data[off : off + size]
    if blob.startswith(b"\x89PNG"):
        px = (w or 256) * (h or 256)
        if best is None or px > best[0]:
            best = (px, blob)
if best is None:
    raise SystemExit("app_icon.ico 里没有 PNG 条目，无法生成 icns")
pathlib.Path("build/icon-src.png").write_bytes(best[1])
print(f"取到 {best[0] ** 0.5:.0f}px 图标，{len(best[1])} 字节")
PY

for s in 16 32 128 256 512; do
    sips -z "$s" "$s" build/icon-src.png --out "build/icon.iconset/icon_${s}x${s}.png" >/dev/null
    d=$((s * 2))
    sips -z "$d" "$d" build/icon-src.png --out "build/icon.iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns build/icon.iconset -o "$BUNDLE/Contents/Resources/AppIcon.icns"
ls -l "$BUNDLE/Contents/Resources/AppIcon.icns"

echo "== Info.plist =="
cat > "$BUNDLE/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>$APP_NAME</string>
    <key>CFBundleDisplayName</key>
    <string>$APP_NAME</string>
    <key>CFBundleExecutable</key>
    <string>$APP_NAME</string>
    <key>CFBundleIdentifier</key>
    <string>$BUNDLE_ID</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$VERSION</string>
    <key>CFBundleVersion</key>
    <string>$VERSION</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.developer-tools</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
</dict>
</plist>
PLIST
plutil -lint "$BUNDLE/Contents/Info.plist"

echo "== ad-hoc 签名（Apple Silicon 上未签名二进制不会启动）=="
codesign --force --deep --sign - "$BUNDLE"
codesign --verify --verbose=2 "$BUNDLE"

echo "== 打包 =="
ditto -c -k --sequesterRsrc --keepParent "$BUNDLE" "$DIST/$APP_NAME-$VERSION-macos-universal.zip"
cp "$BUNDLE/Contents/MacOS/$APP_NAME" "build/$APP_NAME"
(cd build && zip -q "../$DIST/$APP_NAME-$VERSION-macos-universal-cli.zip" "$APP_NAME")
ls -l "$DIST"
