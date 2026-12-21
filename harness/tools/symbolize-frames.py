#!/usr/bin/env python3
"""Symbolize the raw frames of a `sugarplum-vm-lock-sample.gdb` sample (or an apple-skylight-report.txt) on the Mac.

Usage: symbolize-frames.py FILE [--cache PATH] [--slide N] [--thread N]

FILE holds gdb output with `=== Thread N ...` headings, an `rip` register line and `frame I 0xRBP 0xPC` lines. Each
address is looked up in the Big Sur shared cache with `ipsw dyld a2s` (default cache: media/20G1443/dyld/
dyld_shared_cache_x86_64). The VM runs apps with DYLD_SHARED_REGION=private on the same cache; if the addresses do not
resolve, the cache is slid: pass --slide. Addresses outside the cache (the app's own image, anonymous memory) print
as `?`. Needs `ipsw` (nix shell nixpkgs#ipsw or the repository dev shell).
"""
import argparse
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CACHE = ROOT / "media/20G1443/dyld/dyld_shared_cache_x86_64"
RIP = re.compile(r"^rip\s+(0x[0-9a-f]+)")
FRAME = re.compile(r"^frame (\d+) 0x[0-9a-f]+ (0x[0-9a-f]+)")
THREAD = re.compile(r"^=== Thread (\d+)")


def sections(text):
    """(thread number, [(label, address)]) per thread."""
    result, current = [], None
    for line in text.splitlines():
        match = THREAD.match(line)
        if match:
            current = (int(match.group(1)), [])
            result.append(current)
        elif current is not None:
            rip, frame = RIP.match(line), FRAME.match(line)
            if rip:
                current[1].append(("rip", int(rip.group(1), 16)))
            elif frame:
                current[1].append(("frame %s" % frame.group(1), int(frame.group(2), 16)))
    return result


def lookup(cache, address, slide):
    args = ["ipsw", "dyld", "a2s", "--no-color", "-i", "-s", str(slide), str(cache), hex(address)]
    out = subprocess.run(args, capture_output=True, text=True)
    text = (out.stdout or out.stderr).strip().splitlines()
    return text[-1] if out.returncode == 0 and text else "?"


def self_test():
    sample = "=== Thread 1 x ===\nrip            0x7fff24dba740  0x1\nframe 0 0x7ffe0 0x7fff24dba7bd\n=== Thread 2 y ===\n"
    found = sections(sample)
    assert found == [(1, [("rip", 0x7FFF24DBA740), ("frame 0", 0x7FFF24DBA7BD)]), (2, [])], found
    print("self-test ok", file=sys.stderr)
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("file", nargs="?", type=Path)
    ap.add_argument("--cache", type=Path, default=CACHE)
    ap.add_argument("--slide", type=int, default=0)
    ap.add_argument("--thread", type=int, help="only this thread (1 is the main thread)")
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()
    if args.self_test:
        return self_test()
    if not args.file:
        ap.error("give FILE")
    for number, frames in sections(args.file.read_text(errors="replace")):
        if args.thread and number != args.thread:
            continue
        print("=== Thread %d" % number)
        for label, address in frames:
            print("  %-9s %#x  %s" % (label, address, lookup(args.cache, address, args.slide)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
