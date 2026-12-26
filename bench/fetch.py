"""Fetch pinned source only. Never run a repository's install or build hooks."""
import json
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

def fetch(project, dest):
    if dest.exists():
        return
    repo, sha = project['repo'], project['sha']
    url = f'https://codeload.github.com/{repo}/tar.gz/{sha}'
    dest.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        archive = Path(tmp) / 'repo.tar.gz'
        subprocess.run(['curl', '-fsSL', '--retry', '2', '--max-time', '300',
                        '--max-filesize', '150000000', '-o', archive, url], check=True)
        unpack(archive, dest, Path(tmp) / 'tree', sha)

def unpack(archive, dest, tree, sha):
    with tarfile.open(archive, 'r:gz') as tar:
        if tar.pax_headers.get('comment') != sha:
            raise ValueError(f'Unexpected revision in {archive}')
        tar.extractall(tree, filter='data')
    root, = tree.iterdir()
    if root.is_symlink() or not root.is_dir():
        raise ValueError('Expected one repository directory')
    root.rename(dest)

if __name__ == '__main__':
    if len(sys.argv) != 2 or not hasattr(tarfile, 'data_filter'):
        sys.exit('Use Python 3.12 or later. Run python3 bench/fetch.py CORPUS_DIR')
    for item in json.loads(Path(__file__).with_name('projects.json').read_text()):
        print(item['repo'], flush=True)
        fetch(item, Path(sys.argv[1]) / item['repo'] / item['sha'])
