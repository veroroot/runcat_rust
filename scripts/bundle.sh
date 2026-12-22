#!/usr/bin/env bash
# RunCat.app 번들 생성 (메뉴바 전용 앱: Dock 아이콘 없음)
#   ./scripts/bundle.sh            # 현재 아키텍처
#   ./scripts/bundle.sh universal  # Apple Silicon + Intel 유니버설 바이너리
#
# 서명: 기본은 ad-hoc. 고정된 인증서로 서명하면 업데이트해도 macOS 가 같은 앱으로 인식해
#       로그인 항목 · 알림 허용을 다시 묻지 않는다.
#   CODESIGN_IDENTITY="RunCat Local" ./scripts/bundle.sh
#   (사용 가능한 인증서: security find-identity -v -p codesigning)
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
# 제3자 저작물 고지 · 라이선스 (서명 전에 넣어야 한다)
cp THIRD_PARTY_NOTICES.txt "$OUT/Contents/Resources/THIRD_PARTY_NOTICES.txt"
cp third_party/RunCat/LICENSE.txt "$OUT/Contents/Resources/RunCat-LICENSE.txt"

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

if [[ -n "${CODESIGN_IDENTITY:-}" ]]; then
  # 지정한 인증서로 서명 (실패하면 중단해 잘못된 번들이 설치되지 않게 함)
  codesign --force --deep --sign "$CODESIGN_IDENTITY" "$OUT"
  echo "서명: $CODESIGN_IDENTITY"
else
  # 로컬 실행용 ad-hoc 서명 (Apple Silicon 은 서명 없는 바이너리를 실행하지 않음)
  codesign --force --deep --sign - "$OUT" >/dev/null 2>&1 || true
  echo "서명: ad-hoc (업데이트 후 로그인 항목 허용을 다시 물을 수 있음 — README 참고)"
fi

echo "생성 완료: $OUT"
