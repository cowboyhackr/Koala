import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

function run(command, ...args) {
  const result = spawnSync(command, args, { stdio: "inherit" });
  if (result.error) throw result.error;
  if (result.status !== 0) throw Error(command + " failed");
}

function notices(folder) {
  mkdirSync(folder, { recursive: true });
  for (const name of ["LICENSE", "NOTICE"]) copyFileSync(name, join(folder, name));
  run(process.platform === "win32" ? "python" : "python3",
      "scripts/notices.py", join(folder, "ThirdPartyNotices.txt"));
}

function linux(binary) {
  const arch = { x64: "x86_64", arm64: "aarch64" }[process.arch];
  if (!arch) throw Error("AppImage packaging requires x64 or ARM64.");
  const dir = mkdtempSync("dist/.AppDir-");
  try {
    mkdirSync(join(dir, "usr/bin"), { recursive: true });
    copyFileSync(binary, join(dir, "usr/bin/koala"));
    copyFileSync("platform/koala.png", join(dir, "koala.png"));
    notices(join(dir, "usr/share/doc/koala"));
    writeFileSync(join(dir, "AppRun"), '#!/bin/sh\nexec "$(dirname "$0")/usr/bin/koala" "$@"\n', { mode: 0o755 });
    writeFileSync(join(dir, "koala.desktop"), [
      "[Desktop Entry]", "Type=Application", "Name=Koala", "Exec=koala",
      "Icon=koala", "Categories=Utility;", "Terminal=false", "",
    ].join("\n"));
    process.env.ARCH = arch;
    const runtime = process.env.APPIMAGE_RUNTIME;
    run(process.env.APPIMAGETOOL || "appimagetool",
        ...(runtime ? ["--runtime-file", resolve(runtime)] : []), dir, "dist/Koala.AppImage");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

if (process.platform === "darwin") {
  run("bash", "pack-desktop.sh", "--development");
} else if (["linux", "win32"].includes(process.platform)) {
  run("cargo", "build", "--locked", "--release", "--bin", "koala");
  const bin = join(process.env.CARGO_TARGET_DIR || "target", "release");
  mkdirSync("dist", { recursive: true });
  if (process.platform === "win32") {
    notices("dist");
    copyFileSync(join(bin, "koala.exe"), "dist/Koala.exe");
  } else {
    linux(join(bin, "koala"));
  }
} else {
  throw Error("Package Koala on macOS, Windows or Linux.");
}
