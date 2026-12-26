#!/usr/bin/env python3
"""Print a content signature of a directory tree (sha256 hex).

Covers every path, file type, symlink target, the executable bit and file content, and nothing
else (no owner, mtime or other mode bits), so a tree staged to the VM gets the same signature as
its source. Stdlib only; runs on macOS and the Debian VM. Usage: tree-sig.py DIR

tree-sig.py --paths ROOT PATH... [-- PATH...] signs groups of files and directories under ROOT for harness/vm/vm-current.sh. It
prints a line for each group with two signatures: one of the content, as above, and one of each file's inode and ctime, which
tells whether anything was written in between, even if it was put back. A path that does not exist counts as absent. Build
output (target), bytecode and .DS_Store are left out.
"""
import hashlib
import os
import stat
import sys


def file_hash(path: str) -> str:
    fh = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            fh.update(chunk)
    return fh.hexdigest()


def paths(root: str, names: list[str]) -> int:
    content, writes = hashlib.sha256(), hashlib.sha256()

    def add(path: str) -> None:
        rel = os.path.relpath(path, root)
        st = os.lstat(path)
        what = os.readlink(path) if os.path.islink(path) else file_hash(path)
        content.update(f"{rel}\0{stat.S_IFMT(st.st_mode)}\0{int(bool(st.st_mode & stat.S_IXUSR))}\0{what}\0".encode())
        writes.update(f"{rel}\0{st.st_ino}\0{st.st_ctime_ns}\0".encode())

    for name in names:
        path = os.path.join(root, name)
        if os.path.isdir(path) and not os.path.islink(path):
            for top, dirs, files in os.walk(path):
                links = [d for d in dirs if os.path.islink(os.path.join(top, d))]
                dirs[:] = sorted(d for d in dirs if d not in links and d not in ("target", "__pycache__"))
                for file in sorted(files + links):
                    if file != ".DS_Store":
                        add(os.path.join(top, file))
        elif os.path.lexists(path):
            add(path)
        else:
            content.update(f"{name}\0absent\0".encode())
    print(content.hexdigest(), writes.hexdigest())
    return 0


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
            h.update(f"F {rel_path}\0{int(exe)}\0{file_hash(path)}\0".encode())
    print(h.hexdigest())
    return 0


if __name__ == "__main__":
    if len(sys.argv) > 3 and sys.argv[1] == "--paths":
        groups = " ".join(sys.argv[3:]).split(" -- ")
        sys.exit(max(paths(sys.argv[2], group.split()) for group in groups))
    sys.exit(main(sys.argv[1]) if len(sys.argv) == 2 else 2)
