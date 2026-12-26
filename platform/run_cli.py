"""Run a generated single-file CLI. Arguments arrive as JSON, never as shell text."""
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

source = Path(sys.argv[1]).resolve()
args = json.load(sys.stdin)
if not isinstance(args, list) or not all(isinstance(s, str) for s in args):
    sys.exit("Expected an array of string arguments.")

def executable(name):
    search_path = os.environ.get("PATH", os.defpath)
    if sys.platform == "darwin":
        # Finder-launched apps can have a shorter PATH than Terminal.
        search_path = os.pathsep.join([search_path, "/opt/homebrew/bin", "/usr/local/bin",
                                      "/usr/local/go/bin", str(Path.home() / ".cargo/bin"),
                                      str(Path.home() / ".dotnet")])
    path = shutil.which(name, path=search_path)
    if not path:
        sys.exit(f"Install {name} and make it available on the Koala computer's PATH.")
    return path

interpreters = {
    '.py': [sys.executable, '-I'], '.mjs': ['node'], '.ts': ['deno', 'run'],
    '.go': ['go', 'run'], '.java': ['java'], '.swift': ['swift'], '.rb': ['ruby'],
    '.php': ['php'], '.sh': ['bash'], '.ps1': ['pwsh', '-NoProfile', '-File'],
    '.r': ['Rscript'], '.dart': ['dart', 'run'], '.lua': ['lua'], '.pl': ['perl'],
    '.scala': ['scala'], '.cs': ['dotnet', 'run', '--file'], '.kts': ['kotlinc', '-script'],
}
suffix = source.suffix.lower()
if suffix in interpreters:
    name, *options = interpreters[suffix]
    command = [executable(name), *options, str(source)]
    if suffix in ('.cs', '.scala'):
        command.append('--')
    sys.exit(subprocess.call(command + args))
compiler = {'.c': 'cc', '.cpp': 'c++', '.rs': 'rustc'}.get(suffix)
if not compiler:
    sys.exit('Unsupported source file.')
with tempfile.TemporaryDirectory() as temp:
    binary = os.path.join(temp, 'cli.exe' if os.name == 'nt' else 'cli')
    status = subprocess.call([executable(compiler), str(source), '-o', binary])
    sys.exit(status or subprocess.call([binary, *args]))
