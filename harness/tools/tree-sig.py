#!/usr/bin/env python3
"""Print a content signature of a directory tree (sha256 hex).

Covers every path, file type, symlink target, the executable bit and file content, and nothing
else (no owner, mtime or other mode bits), so a tree staged to the VM gets the same signature as
its source. Stdlib only; runs on macOS and the Debian VM. Usage: tree-sig.py DIR
"""
import hashlib
import os
import stat
import sys


def main(root: str) -> int:
    if not os.path.isdir(root):
        print(f"not a directory: {root}", file=sys.stderr)
        return 2
    h = hashlib.sha256()
    for top, dirs, files in os.walk(root):
        dirs.sort()
        rel = os.path.relpath(top, root)
        h.update(f"D {rel}\0".encode())
        for name in sorted(files + [d for d in dirs if os.path.islink(os.path.join(top, d))]):
            if name == ".DS_Store":
                continue
            path = os.path.join(top, name)
            rel_path = os.path.relpath(path, root)
            if os.path.islink(path):
                h.update(f"L {rel_path}\0{os.readlink(path)}\0".encode())
                continue
            exe = bool(os.lstat(path).st_mode & stat.S_IXUSR)
            fh = hashlib.sha256()
            with open(path, "rb") as f:
                for chunk in iter(lambda: f.read(1 << 20), b""):
                    fh.update(chunk)
            h.update(f"F {rel_path}\0{int(exe)}\0{fh.hexdigest()}\0".encode())
    print(h.hexdigest())
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]) if len(sys.argv) == 2 else 2)
