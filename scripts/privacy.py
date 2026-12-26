"""Inspect the git index. Never print captured strings or contact a third party."""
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
