#!/usr/bin/env bash
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
mkdir -p build/tools build/AppDir/usr/bin dist
curl --fail --silent --show-error --location --retry 3 \
  https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
  -o build/tools/appimagetool
curl --fail --silent --show-error --location --retry 3 \
  https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
  -o build/tools/runtime
sha256sum -c <<'SUMS'
ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0  build/tools/appimagetool
2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  build/tools/runtime
SUMS
chmod +x build/tools/appimagetool
cp -a dist/Respect2Mania build/AppDir/usr/bin/
install -m 755 packaging/AppRun build/AppDir/
install -m 644 packaging/respect2mania.desktop packaging/respect2mania.png build/AppDir/
install -m 644 LICENSE build/AppDir/
ln -sfn respect2mania.png build/AppDir/.DirIcon
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 build/tools/appimagetool \
  --no-appstream --comp zstd --mksquashfs-opt=-Xcompression-level --mksquashfs-opt=19 \
  --runtime-file build/tools/runtime build/AppDir dist/Respect2Mania-linux-x86_64.AppImage
chmod +x dist/Respect2Mania-linux-x86_64.AppImage
