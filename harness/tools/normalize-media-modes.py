#!/usr/bin/env python3
"""Normalize file modes in a tree extracted with `ipsw ota extract`.

ipsw writes every file 0644 and every directory 0750, which drops the executable bit of
Mach-O binaries and makes the tree unreadable to other users. This sets directories to
0755, Mach-O files (thin or fat, either byte order) to 0755 and other files to 0644.
Symlinks are left alone. Usage: normalize-media-modes.py DIR...
"""
import os
import stat
import sys

MACH_O_MAGIC = {
    b"\xfe\xed\xfa\xce", b"\xfe\xed\xfa\xcf", b"\xce\xfa\xed\xfe", b"\xcf\xfa\xed\xfe",
    b"\xca\xfe\xba\xbe", b"\xbe\xba\xfe\xca", b"\xca\xfe\xba\xbf", b"\xbf\xba\xfe\xca",
}


def want_mode(path: str) -> int:
    with open(path, "rb") as f:
        return 0o755 if f.read(4) in MACH_O_MAGIC else 0o644


def main(roots: list[str]) -> int:
    changed = 0
    for root in roots:
        if not os.path.isdir(root):
            print(f"not a directory: {root}", file=sys.stderr)
            return 2
        for top, dirs, files in os.walk(root):
            for name, mode in [(d, 0o755) for d in dirs] + [(f, None) for f in files]:
                path = os.path.join(top, name)
                if os.path.islink(path):
                    continue
                want = mode if mode is not None else want_mode(path)
                if stat.S_IMODE(os.lstat(path).st_mode) != want:
                    os.chmod(path, want)
                    changed += 1
        os.chmod(root, 0o755)
    print(f"normalized modes: {changed} changed")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
