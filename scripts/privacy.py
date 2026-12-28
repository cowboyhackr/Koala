"""Inspect the git index. Never print captured strings or contact a third party."""
import hashlib
import io
import re
import subprocess
import sys
from pathlib import PurePosixPath

def git(*args):
    return subprocess.check_output(["git", *args])

checks = {
    "home directory": rb'(?:/[U]sers/|[A-Z]:\\+Users\\+)(?!me/|example/|demo/)[^/\\\s]+[/\\]',
    "private key": rb'-----BEGIN (?:[A-Z0-9]+ )?PRIVATE KEY-----',
    "record identifier": rb'\b[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}\b',
}
mail = re.compile(rb'[a-zA-Z0-9_+.%-]+@([a-zA-Z0-9.-]+\.[a-zA-Z]{2,})')
allowed = {b'example.com', b'example.org', b'example.net', b'example.pages.dev',
           b'users.noreply.github.com'}
# Pin reviewed idle frames so replacement binaries still require review.
idle_frames = {
    "platform/idle/pose-0000.png": "fd7885aeb9795b8e3dcf4f14a01249d03db4dcc0a2f3f579b6eb3028171e00a0",
    "platform/idle/pose-0100.png": "a7c1129cf0f149f272997687ee06c193ea0f294c6cf37e9ea6b7152497026494",
    "platform/idle/pose-0200.png": "4a44e9c50c545ca0125c6a7354478176a2aa45e9ec38566cb4023127b48f512e",
    "platform/idle/pose-0201.png": "894f8d30cfa347e8f60d62abfce5d804394583cddeed7e9ee5efc68974867872",
    "platform/idle/pose-1000.png": "2421bdf3fa15d7c7cf3ba49184ed6699fa19820721f863837ed37c2498a34284",
    "platform/idle/pose-1010.png": "fc9dc211a6574b3a87d56adde949dddd3f38db9a7c588714675a695671be318f",
    "platform/idle/pose-1202.png": "779685bded7bbc65729b65dfb3ebc9e765cfa191acffbe19a011858eafea1ffe",
    "platform/idle/pose-1204.png": "99e2e19444371acc0772656192eb310853e8731040353109f384c32d7e984e6c",
    "platform/idle/pose-1214.png": "2ba9c4f95ddfe4594290cb292fe12796b2f30437dc5d71120d30917d0153a4ae",
}
bad = False
entries = git('ls-files','--stage','-z').split(b'\0')
blobs = io.BytesIO(subprocess.check_output(['git', 'cat-file', '--batch'],
    input=b''.join(row.split()[1]+b'\n' for row in entries if row)))
for raw in entries:
    if not raw:
        continue
    header, name = raw.split(b'\t', 1)
    mode, oid, stage = header.split()
    path = PurePosixPath(name.decode('utf-8'))
    if mode not in (b'100644', b'100755') or stage != b'0':
        sys.exit("Unexpected index entry. Review links and conflicts.")
    if (path.suffix in {'.json','.yml','.yaml'} and
        str(path) not in ('package.json','package-lock.json') and
        path.parts[:2] != ('.github','workflows')):
        sys.exit('Review structured data before committing.')
    actual, kind, size = blobs.readline().split()
    if actual != oid or kind != b'blob':
        sys.exit('Invalid index entry.')
    contents = blobs.read(int(size))
    blobs.read(1)
    if b'\0' in contents and str(path) not in ('platform/koala.png', 'docs/chat.png'):
        if idle_frames.get(str(path)) != hashlib.sha256(contents).hexdigest():
            sys.exit("Review new binary assets before committing.")
    for kind, pattern in checks.items():
        if re.search(pattern, contents):
            print(path, kind)
            bad = True
    for address in mail.finditer(contents):
        domain = address[1].lower()
        if domain not in allowed and not domain.endswith((b'.invalid',b'.test')):
            print(path, 'review email domain')
            bad = True
            break
ignored=git('ls-files','-ci','--exclude-standard','-z')
if ignored:
    sys.exit("Remove ignored files from the index.")
if bad:
    sys.exit('Review possible private data before committing.')
print('Index privacy checks passed.')
