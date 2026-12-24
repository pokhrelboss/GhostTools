"""Stops a release if the upstream name is left anywhere but in the licence.

usage: namecheck.py <owner/name of the upstream repository> [commit range]
"""
import pathlib
import subprocess
import sys

from rebrand import VERBATIM, pattern

IMAGES = {".png", ".ico", ".jpg", ".jpeg", ".gif", ".webp", ".svg", ".bmp"}


def git(*args):
    return subprocess.run(["git", *args], check=True, capture_output=True).stdout.decode("utf-8", "replace")


def main(upstream, commits="HEAD"):
    find = pattern(upstream.split("/")[1])
    # Images cannot be searched for text, so a new one needs a person to look.
    known = set(pathlib.Path(__file__).with_name("images.txt").read_text("utf-8").split("\n"))
    found = []
    for name in filter(None, git("ls-files", "-z").split("\0")):
        path = pathlib.Path(name)
        if find.search(name):
            found.append(f"file name: {name}")
        if path.suffix.lower() in IMAGES and name not in known:
            found.append(f"unchecked image: {name}")
        if name not in VERBATIM:
            text = path.read_bytes().decode("utf-8", "ignore")
            found += [f"{name}:{n}" for n, line in enumerate(text.split("\n"), 1) if find.search(line)]
    if find.search(git("log", "--format=%an %ae %cn %ce %B", commits)):
        found.append("commit messages")
    print("\n".join(found) if found else "No leftover name.")
    return bool(found)


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
