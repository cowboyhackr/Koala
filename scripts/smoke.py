"""Run an actual GPUI window on a disposable profile and wait for a rendered frame."""
from pathlib import Path
import os
import tempfile
import subprocess
import sys

executable = Path(sys.argv[1]).resolve(strict=True)
# If another build replaces the snapshot binary, the release executable must
# stop before it reads or creates a workspace, even with no startup arguments.
with tempfile.TemporaryDirectory() as root:
    env = dict(os.environ, HOME=root, USERPROFILE=root, BB_VIEW="verify",
               BB_SNAPSHOT=str(Path(root) / "test.png"))
    rejected = subprocess.run([str(executable)], env=env, capture_output=True, timeout=30)
    if (rejected.returncode == 0 or b"requires a snapshot build" not in rejected.stderr
            or (Path(root) / ".koala").exists()
            or (Path(root) / "Library/Application Support/Koala").exists()):
        sys.exit("The release executable did not reject the capture request safely")

for width in (1180, 390):
    check = subprocess.run([str(executable), "--smoke-test", str(width)],
                           stdout=subprocess.PIPE, timeout=90, check=True)
    if b"Koala frame ready" not in check.stdout:
        sys.exit("Koala exited before rendering a window")
    print(f"Verified the {width}-point launch", flush=True)
