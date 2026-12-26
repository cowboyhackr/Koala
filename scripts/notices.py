"""Collect the license texts from locked dependencies for the current host."""
from pathlib import Path
import json
import subprocess
import sys

host = next(line.split()[1] for line in subprocess.check_output(
    ["rustc", "-vV"], text=True).splitlines() if line.startswith("host:"))
packages = json.loads(subprocess.check_output([
    "cargo", "metadata", "--locked", "--format-version", "1",
    "--filter-platform", host]))["packages"]
texts = {}
missing = []
for package in sorted(packages, key=lambda p: (p["name"], p["version"])):
    if package["name"] == "koala":
        continue
    folder = Path(package["manifest_path"]).parent
    label = f'{package["name"]} {package["version"]} ({package["license"]})'
    files = [p for p in folder.iterdir() if p.name.upper().startswith(
        ("LICENSE", "LICENCE", "COPYING", "NOTICE", "COPYRIGHT"))]
    if package["license_file"]:
        files.append(folder / package["license_file"])
    if not files:
        missing.append(label)
    for path in sorted(files):
        if path.is_file():
            text = path.read_text(encoding="utf-8", errors="replace").strip()
            texts.setdefault(text, []).append(label)
with Path(sys.argv[1]).open("w", encoding="utf-8") as out:
    for text, names in texts.items():
        out.write("\n".join(sorted(set(names))) + "\n\n" + text + "\n\n")
    if missing:
        out.write("Packages without a root license file\n" + "\n".join(missing) + "\n")
print(f"Collected notices for {len(packages)-1} dependencies. {len(missing)} require manual review.")
