"""Run an actual GPUI window on a disposable profile and wait for a rendered frame."""
from pathlib import Path
import subprocess
import sys

executable = Path(sys.argv[1]).resolve(strict=True)
for width in (1180, 390):
    check = subprocess.run([str(executable), "--smoke-test", str(width)],
                           stdout=subprocess.PIPE, timeout=90, check=True)
    if b"Koala frame ready" not in check.stdout:
        sys.exit("Koala exited before rendering a window")
    print(f"Verified the {width}-point launch", flush=True)
