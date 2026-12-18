#!/usr/bin/env bash
# RunCat.app 번들 생성 (메뉴바 전용 앱: Dock 아이콘 없음)
#   ./scripts/bundle.sh            # 현재 아키텍처
#   ./scripts/bundle.sh universal  # Apple Silicon + Intel 유니버설 바이너리
set -euo pipefail
cd "$(dirname "$0")/.."

APP_NAME="RunCat"
OUT="target/release/${APP_NAME}.app"

if [[ "${1:-}" == "universal" ]]; then
  rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
  cargo build --release --target aarch64-apple-darwin
  cargo build --release --target x86_64-apple-darwin
  BIN="target/release/runcat-universal"
  lipo -create -output "$BIN" \
    target/aarch64-apple-darwin/release/runcat \
    target/x86_64-apple-darwin/release/runcat
else
  cargo build --release
  BIN="target/release/runcat"
fi

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"

rm -rf "$OUT"
mkdir -p "$OUT/Contents/MacOS" "$OUT/Contents/Resources"
cp "$BIN" "$OUT/Contents/MacOS/${APP_NAME}"
cp assets/AppIcon.icns "$OUT/Contents/Resources/AppIcon.icns"

cat > "$OUT/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>${APP_NAME}</string>
  <key>CFBundleDisplayName</key><string>${APP_NAME}</string>
  <key>CFBundleIdentifier</key><string>local.runcat.rust</string>
  <key>CFBundleExecutable</key><string>${APP_NAME}</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${VERSION}</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

# 로컬 실행용 ad-hoc 서명 (Apple Silicon 은 서명 없는 바이너리를 실행하지 않음)
codesign --force --deep --sign - "$OUT" >/dev/null 2>&1 || true

echo "생성 완료: $OUT"
