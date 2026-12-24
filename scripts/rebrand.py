"""Renames an unmodified upstream source tree to GhostTools.

usage: rebrand.py <folder> <owner/name of the upstream repository>

Mechanical and repeatable, so every version is renamed the same way. Changes
made by hand live on main and are merged with the result.
"""
import pathlib
import re
import shutil
import sys

NEW = "GhostTools"
REPO = "pokhrelboss/GhostTools"
# Workflows, icons and screenshots are our own.
DROPPED = [".github", "icon.ico", "tray.png", "ui/mark.png", "docs/menu.png", "docs/menu-compact.png", "docs/tools"]
# The licence keeps its copyright line.
VERBATIM = {"LICENSE"}


def pattern(old):
    # Not the ordinary words that start the same, nor the crate color_*.
    return re.compile(rf"(?<!color_){old}(?!i[tz]|um)", re.I)


def rename(text, upstream):
    old = upstream.split("/")[1]

    def swap(m):
        word, after = m[0], m.string[m.end():m.end() + 1]
        if word.isupper() and after == "_":
            return NEW.upper()
        return NEW.lower() if word.islower() else NEW

    text = re.sub(re.escape(upstream), REPO, text, flags=re.I)
    return pattern(old).sub(swap, text)


def lockfile(text):
    # Cargo wants the packages sorted, so the renamed one has to move.
    head, *blocks = text.split("[[package]]\n")
    blocks = [b.rstrip("\n") + "\n\n" for b in blocks]
    blocks.sort(key=lambda b: re.search(r'name = "(.+)"', b)[1])
    return (head + "".join("[[package]]\n" + b for b in blocks)).rstrip("\n") + "\n"


def main(root, upstream):
    for name in DROPPED:
        path = root / name
        shutil.rmtree(path) if path.is_dir() else path.unlink(missing_ok=True)
    for path in sorted(root.rglob("*"), reverse=True):
        rel = path.relative_to(root).as_posix()
        if rel.startswith(".git/") or rel == ".git" or rel in VERBATIM:
            continue
        if path.is_file():
            old = path.read_bytes()
            try:
                text = old.decode("utf-8")
            except UnicodeDecodeError:
                text = None
            if text is not None:
                new = rename(text, upstream)
                if rel == "Cargo.lock":
                    new = lockfile(new)
                if new.encode() != old:
                    path.write_bytes(new.encode())
        name = rename(path.name, upstream)
        if name != path.name:
            path.rename(path.with_name(name))


if __name__ == "__main__":
    main(pathlib.Path(sys.argv[1]), sys.argv[2])
