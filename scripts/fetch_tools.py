"""Downloads the runtime tools of a version and checks them against tools.sha256.

usage: fetch_tools.py <owner/name of the upstream repository> <version>
"""
import hashlib
import pathlib
import sys
import tempfile
import urllib.request
import zipfile


def main(upstream, version):
    name = upstream.split("/")[1]
    url = f"https://github.com/{upstream}/releases/download/v{version}/{name}-{version}-Windows-x64.zip"
    wanted = [line.split() for line in pathlib.Path("tools.sha256").read_text("utf-8").splitlines()]
    with tempfile.TemporaryFile() as file:
        with urllib.request.urlopen(url, timeout=60) as r:
            while chunk := r.read(1 << 20):
                file.write(chunk)
        with zipfile.ZipFile(file) as archive:
            for digest, tool in wanted:
                data = archive.read(f"{name}/tools/{tool}")
                if hashlib.sha256(data).hexdigest() != digest:
                    raise SystemExit(f"Hash mismatch: {tool}")
                pathlib.Path("tools", tool).write_bytes(data)
    print(f"{len(wanted)} tools verified.")


if __name__ == "__main__":
    main(*sys.argv[1:])
