"""Build the snapshot target, then capture every registered test route at two widths."""
from pathlib import Path
import json
import os
import struct
import shutil
import sys
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent
ROUTES = """
reflection desktop-page mobile-page page-options page-assets private-tree private-tree-full checks summary summary-timing
dark-settings dark-rich dark-agent dark-model dark-changes dark-tools dark-connections
groups edit-group delete-group agent-actions agent-connectors agent-paths agent-no-paths agent-accounts agent-tools agent-research agent-continuous script-files markdown-result markdown-chat agent-contexts inbox message mail-empty mail-truncated release open-path
local-api network-models network-server saved-server zoho zoho-imap mailboxes mail-threads automatic-reply reply-authorization reply-draft reply-saved reply-review reply-delivery youtube cloudflare publishing public-copy published-site program source-answer delivered-goal program-answer program-files program-source generated-tool cli-tool new-draft new-folder folder-draft chat-files chat-subfolder project-actions project-names move-destination chat-actions delete-chat delete-agent remove-project rename-chat project-tools-empty enabled-tools disabled-tools context-history context-review context-access context-tree context-evidence context-people context-relationships context-people-review context-link-new context-people-access context-pending context-records context-new context-add context-empty-review context-runs context-preview email-processor search-engines changes open-files file-actions chat-file-actions eval-overview eval-history eval-scorecard eval-cases eval-tests eval-trials
eval-costs preview preview-last preview-legacy flow flow-stream stream-events stream-field flow-assistance flow-search flow-expanded flow-imported flow-imported-search flow-imported-raw flow-fields flow-matches flow-messages flow-tools flow-data raw formatted error-detail chat-failure dark-chat-failure failed-turn failure-json imported-limit stream-limit flow-limit flow-empty-error
model-response json-detail memory tree tree-matches tree-long tree-settings queue imports evidence
sources identity-review edit-agent records records-selected records-archived run-records agent-run agent-running agent-run-metrics agent-run-mail inspector run-goal run-mail run-mail-open run-files run-pages run-requests run-no-request run-no-response run-messages run-messages-end run-responses run-json retry
library passage findings candidates questions coverage timeline folder benchmark benchmark-report benchmark-models chat connected-chat zoom-chat zoom-settings zoom-out offline online-empty offline-settings multiline long-prompt chat-long chat-short chat-waiting chat-working chat-stream chat-thinking chat-metrics chat-failed-import mail-collapsed mail-expanded dictation dictate-instructions populated rich chat-fields menu
code files terminal dark-terminal terminal-bar terminal-line terminal-symbols workspace workspace-full workspace-chat browser-help browser-review reopen-failed reopening browser-list browser-picker source-reader source-history page page-failed page-return agent agents agent-index agent-info agent-expanded agent-workspace agent-workspace-page
yaml evals contexts skip settings model model-testing model-passed model-failed model-requests model-unlimited model-generation provider provider-add connect-server add-model pull-model model-loaded model-missing network network-access file-share-actions file-share file-shared network-file-request network-projects network-runs network-run-once network-login network-offline
project edit-project project-memory project-groups project-access project-picker-empty project-picker-long project-tool connections project-paths project-browse project-file project-new-file project-readonly tools tools-computer demo demo-entry demo-pressed demo-done branding history history-import tools-used file-history file-import file-read-only workspace-locked save-failed save-restore
group script delete-tool command-input builtin-tool google google-limits page-builder page-unlimited wide-script max-script wide-project max-project python python-markdown mail mail-connected mail-check mail-oauth mail-pending activity unread tooltype
connection execution execution-list repository disabled-connection disabled-list architecture roadmap
""".split()


def build(directory):
    command = [
        "cargo", "build", "--release", "--locked", "--offline", "--features",
        "snapshots", "--bin", "koala", "--message-format=json",
    ]
    result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    if result.returncode:
        raise SystemExit(result.stderr + result.stdout)
    for line in result.stdout.splitlines():
        obj = json.loads(line)
        if obj.get("executable") and obj["target"]["name"] == "koala":
            assert "snapshots" in obj["features"]
            # Retain a private executable even if Cargo rebuilds the release target.
            path = Path(directory) / Path(obj["executable"]).name
            shutil.copy2(obj["executable"], path)
            verified = subprocess.check_output(
                [path, "--snapshot-build"], timeout=15,
                env=dict(os.environ, HOME=directory, USERPROFILE=directory, BB_VIEW="verify"))
            if verified.strip() != b"Koala snapshot build":
                raise RuntimeError("Missing isolated snapshot executable")
            return str(path)
    raise RuntimeError("Missing snapshot build")


def capture(binary, output, view, width):
    path = output / f"{view}-{width}.png"
    with tempfile.TemporaryDirectory(prefix="gpui-view-") as profile:
        env = dict(os.environ, BB_VIEW=view, BB_WIDTH=str(width),
                   BB_SNAPSHOT=str(path), TMPDIR=profile, HOME=profile, USERPROFILE=profile)
        subprocess.run([binary], env=env, timeout=15, check=True)
    with path.open("rb") as image:
        header = image.read(24)
    if header[:8] != bytes.fromhex("89504e470d0a1a0a"):
        raise RuntimeError(f"Missing PNG for {view}")
    w, h = struct.unpack(">II", header[16:])
    if min(w, h) < 320 or abs(w / h - width / 748) > .005:
        raise RuntimeError(f"Unexpected viewport for {view} at {width} ({w} × {h})")


if __name__ == "__main__":
    subprocess.run(["node", "--test", "verify-sharing.mjs"], cwd=ROOT, check=True, timeout=30)
    sandbox = tempfile.TemporaryDirectory(prefix="koala-verify-")
    executable = build(sandbox.name)
    if sys.platform == "darwin":
        subprocess.run([executable, "--check-preview-storage"], cwd=ROOT, check=True, timeout=25)
    subprocess.run(["cargo", "test", "--locked", "--offline", "--release",
                    "--features", "snapshots", "--bin", "koala",
                    "--", "--ignored", "--exact", "tests::repair_layout_before_completion","tests::generate_and_repair_page"],
                   env=dict(os.environ, BB_TEST_MEASURE_EXE=executable), cwd=ROOT,
                   check=True, timeout=180)
    subprocess.run(["cargo", "test", "--locked", "--offline", "--release",
                    "--features", "snapshots", "--bin", "koala",
                    "--", "--ignored", "--exact", "browser::offline_search_controls", "google::extract_results",
                    "terminal::compare_xterm_buffers", "browser::interactive_public_document","browser::resources::external_script_and_api"],
                   env=dict(os.environ, BB_TEST_MEASURE_EXE=executable), cwd=ROOT,
                   check=True, timeout=180)
    subprocess.run(["cargo", "test", "--locked", "--offline", "--release",
                    "--features", "snapshots", "--bin", "koala",
                    "--", "--ignored", "--exact", "browser_checks::interactive_documents","tree_preview::preview_actions","assets::preview_with_files"],
                   env=dict(os.environ, BB_TEST_MEASURE_EXE=executable), cwd=ROOT,
                   check=True, timeout=180)
    reader = ROOT / "dist/Koala.app/Contents/MacOS/KoalaDocumentReader"
    if reader.is_file():
        subprocess.run(["cargo", "test", "--locked", "--offline", "--release",
                        "--features", "snapshots", "--bin", "koala",
                        "--", "--ignored", "--exact", "reader::pdf_text_and_vision",
                        "browser::read_visible_research_page"],
                       env=dict(os.environ, BB_TEST_DOCUMENT_READER=str(reader),
                                BB_TEST_MEASURE_EXE=executable), cwd=ROOT,
                       check=True, timeout=180)
    directory = Path(tempfile.mkdtemp(prefix="gpui-views-"))
    print(directory, flush=True)
    for route in ROUTES:
        for size in (1180, 390):
            capture(executable, directory, route, size)
    compare = [executable, "--compare-views", directory]
    if os.environ.get("BB_REFERENCE_DIR"):
        compare.append(os.environ["BB_REFERENCE_DIR"])
    subprocess.run(compare, input=json.dumps(ROUTES).encode(), check=True, timeout=180)
    print(f"Verified {2 * len(ROUTES)} captures")
