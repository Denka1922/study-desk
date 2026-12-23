#!/usr/bin/env bash
# Builds the Android Studio zip for Windows: short paths, no node_modules.
#
#   bash scripts/pack-android-zip.sh OUT.zip
#
# Why: Windows stops unpacking at 260 characters per path. Capacitor's plugin
# sources sit deep inside node_modules, so two Kotlin files were skipped and the
# app crashed on start (its manifest names classes that were missing).
# Here the Android parts of the two plugins are copied to mobile/android/p/an and p/ln.
set -euo pipefail
OUT=$(realpath -m "${1:?usage: pack-android-zip.sh OUT.zip}")
SRC=$(cd "$(dirname "$0")/.." && pwd)
TMP=$(mktemp -d)
ROOT="$TMP/StudyDesk"
mkdir -p "$ROOT"
git -C "$SRC" archive HEAD mobile PLAY-STORE.md | tar -x -C "$ROOT"
test -f "$SRC/app/index.html" || { echo "build the page first: bash scripts/build-ui.sh"; exit 1; }
mkdir -p "$ROOT/mobile/android/app/src/main/assets/public"
cp "$SRC/app/index.html" "$ROOT/mobile/android/app/src/main/assets/public/index.html"
(cd "$ROOT/mobile" && npm ci --ignore-scripts --no-audit --no-fund >/dev/null)
NM="$ROOT/mobile/node_modules/@capacitor"
mkdir -p "$ROOT/mobile/android/p"
cp -r "$NM/android/capacitor" "$ROOT/mobile/android/p/an"
cp -r "$NM/local-notifications/android" "$ROOT/mobile/android/p/ln"
rm -rf "$ROOT/mobile/node_modules"
cat > "$ROOT/mobile/android/capacitor.settings.gradle" <<'GRADLE'
// Windows-safe copy: the plugin sources live in android/p (short paths), not in node_modules.
include ':capacitor-android'
project(':capacitor-android').projectDir = new File(settingsDir, 'p/an')

include ':capacitor-local-notifications'
project(':capacitor-local-notifications').projectDir = new File(settingsDir, 'p/ln')
GRADLE
cat > "$ROOT/OKU-BENI.txt" <<'TXT'
Study Desk Android
1) Zip'i KISA bir klasore ac (ornek: C:\sd).
2) Android Studio > Open > mobile\android klasorunu sec.
3) Gradle esitlenince Run. Hicbir dosyayi atlama.
Not: "npm run sync" kullanacaksan once mobile klasorunde "npm install" calistir.
TXT
# checks
cmp "$ROOT/mobile/android/app/src/main/assets/public/index.html" "$SRC/app/index.html"
grep -q 'gradle-8.14.3' "$ROOT/mobile/android/gradle/wrapper/gradle-wrapper.properties"
test -f "$ROOT/mobile/android/p/ln/src/main/kotlin/com/capacitorjs/plugins/localnotifications/LocalNotificationRestoreReceiver.kt"
test -f "$ROOT/mobile/android/p/ln/src/main/kotlin/com/capacitorjs/plugins/localnotifications/LocalNotificationsAssetProvider.kt"
MAXP=$(cd "$TMP" && find StudyDesk -type f | awk '{ if (length($0)>m) m=length($0) } END{print m}')
echo "longest path inside zip: $MAXP characters"
[ "$MAXP" -le 180 ] || { echo "a path is too long for Windows"; exit 1; }
rm -f "$OUT"
(cd "$TMP" && zip -qr "$OUT" StudyDesk)
echo "ok: $OUT"
