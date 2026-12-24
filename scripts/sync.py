"""Brings a new upstream version into main.

usage: sync.py <owner/name of the upstream repository> [tag]

The renamed upstream source is committed to the branch "imported" and merged
into main. Stops without a release when the merge needs a person.
"""
import io
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

import rebrand


def git(*args, cwd=None):
    return subprocess.run(["git", *args], check=True, capture_output=True, cwd=cwd).stdout


def numbers(tag):
    m = re.fullmatch(r"v?(\d+)\.(\d+)\.(\d+)", tag.strip())
    if not m:
        raise SystemExit("Not a normal version")
    return tuple(map(int, m.groups()))


def version(ref):
    return re.search(r'^version = "(.+)"', git("show", f"{ref}:Cargo.toml").decode(), re.M)[1]


def latest(upstream):
    request = urllib.request.Request(f"https://api.github.com/repos/{upstream}/releases/latest")
    if os.environ.get("GH_TOKEN"):
        request.add_header("Authorization", "Bearer " + os.environ["GH_TOKEN"])
    with urllib.request.urlopen(request, timeout=30) as r:
        return json.load(r)["tag_name"]


def main(upstream, tag=None):
    tag = tag or latest(upstream)
    current = version("imported")
    if numbers(tag) <= numbers(current):
        print(f"Already on {current}.")
        return
    new = ".".join(map(str, numbers(tag)))
    print(f"Updating {current} to {new}.")
    # Fetched into a repository of its own, so its history never mixes with ours.
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        source, tree = pathlib.Path(tmp, "source"), pathlib.Path(tmp, "tree")
        git("init", "-q", str(source))
        git("fetch", "-q", "--depth", "1", f"https://github.com/{upstream}.git", f"refs/tags/{tag}", cwd=source)
        archive = git("archive", "FETCH_HEAD", cwd=source)
        git("worktree", "add", "-q", str(tree), "imported")
        try:
            for item in tree.iterdir():
                if item.name != ".git":
                    shutil.rmtree(item) if item.is_dir() else item.unlink()
            with tarfile.open(fileobj=io.BytesIO(archive)) as tar:
                tar.extractall(tree, filter="data")
            rebrand.main(tree, upstream)
            if version("imported") == new or numbers(tag) != numbers(
                re.search(r'^version = "(.+)"', (tree / "Cargo.toml").read_text("utf-8"), re.M)[1]
            ):
                raise SystemExit("The tag and the version in Cargo.toml differ")
            git("add", "-A", "-f", cwd=tree)
            git("commit", "-q", "-m", f"Import version {new}", cwd=tree)
        finally:
            git("worktree", "remove", "--force", str(tree))
    merge = subprocess.run(["git", "merge", "--no-ff", "-m", f"Update to {new}", "imported"], capture_output=True)
    if merge.returncode:
        files = git("diff", "--name-only", "--diff-filter=U").decode().splitlines()
        # Our wording wins in the guides. Code needs a person.
        code = [f for f in files if not f.endswith(".md")]
        if code or not files:
            raise SystemExit("Merge by hand:\n" + "\n".join(code or [merge.stderr.decode()]))
        git("checkout", "--ours", "--", *files)
        git("add", "--", *files)
        git("commit", "-q", "--no-edit")
    print(f"Merged {new}.")


if __name__ == "__main__":
    main(*sys.argv[1:])
