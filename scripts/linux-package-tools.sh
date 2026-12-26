#!/bin/sh
# Pinned x86-64 packaging dependencies. Keep downloads out of the source tree.
set -eu
mkdir -p dist/tools
cd dist/tools
curl -fLsS --retry 3 --connect-timeout 15 --max-time 120 -o appimagetool https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
curl -fLsS --retry 3 --connect-timeout 15 --max-time 120 -o runtime https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
sha256sum -c <<'SUMS'
ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0  appimagetool
2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  runtime
SUMS
chmod 755 appimagetool
