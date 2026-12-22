#!/usr/bin/env python3
"""Compare our SkyLight's exported constants with Big Sur's (build 20G1443).

`crates/skylight-ffi/src/constants.rs` exports CFStrings and 32-bit integers under Apple's symbol names. Apps use
the values as dictionary keys and notification names, so a wrong one fails silently. This tool reads the same symbols
from SkyLight in the pinned shared cache and prints every constant that differs.

Usage:
  skylight-constants.py [--cache PATH] [--source FILE.rs]
  skylight-constants.py --self-test

Exits 1 if a constant differs or Apple's SkyLight has no such symbol, and 2 if the comparison can't be made. Needs
`ipsw` and `nm`, as `skylight-mig-table.py`, whose image reader it uses. Nothing is written outside a temporary
directory, and only the constants' values are printed. `--self-test` needs no Apple media.
"""
import argparse
import importlib.util
import re
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "crates/skylight-ffi/src/constants.rs"

_spec = importlib.util.spec_from_file_location("mig_table", Path(__file__).with_name("skylight-mig-table.py"))
mig = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(mig)
ToolError = mig.ToolError

BLOCKS = ("cf_strings! {", "integers! {")  # The macros of constants.rs, each closed by a "}" line
STRING = re.compile(r'(\w+)(?: = "([^"\\]*)")?;')  # With no value, the string is its own name
INTEGER = re.compile(r'(\w+): [iu]32 = (-?\w+);')
CFSTRING_ENCODINGS = {0x7C8: ("latin-1", 1), 0x7D0: ("utf-16-le", 2)}  # CFString flags: encoding, bytes per unit


def parse_source(text):
    """{name: value} of every constant, a str or an int. A definition in any other form is an error, not skipped."""
    constants, block = {}, None
    for number, line in enumerate(text.splitlines(), 1):
        if block is None:
            block = line if line in BLOCKS else None
            continue
        if line == "}":
            block = None
            continue
        line = line.strip()
        if not line or line.startswith("//"):
            continue
        if block == BLOCKS[0] and (m := STRING.fullmatch(line)):
            name, value = m[1], m[1] if m[2] is None else m[2]
        elif block == BLOCKS[1] and (m := INTEGER.fullmatch(line)):
            name, value = m[1], int(m[2], 0)
        else:
            raise ToolError(f"line {number}: unrecognized constant: {line}")
        if name in constants:
            raise ToolError(f"line {number}: {name} is defined twice")
        constants[name] = value
    if not constants:
        raise ToolError("the source defines no constants")
    return constants


def exported_symbols(image):
    """{name: address}. Not `mig.nm_symbols`, which leaves out the read-only data GNU nm marks `R`."""
    out = subprocess.run(["nm", "-g", str(image)], capture_output=True, text=True, check=True).stdout
    return {parts[2]: int(parts[0], 16) for parts in map(str.split, out.splitlines()) if len(parts) == 3}


def read(data, segs, va, fmt):
    off = mig.va_to_off(segs, va)
    if off is None or off + struct.calcsize(fmt) > len(data):
        raise ToolError(f"address {va:#x} is not in the image")
    return struct.unpack_from(fmt, data, off)


def read_cfstring(data, segs, base, va):
    """The contents of the constant CFString that the pointer at `va` names."""
    (pointer,) = read(data, segs, va, "<Q")
    _isa, flags, chars, length = read(data, segs, mig.decode_ptr(pointer, base), "<QQQQ")
    if flags not in CFSTRING_ENCODINGS:
        raise ToolError(f"address {va:#x} does not point to a constant CFString (flags {flags:#x})")
    encoding, width = CFSTRING_ENCODINGS[flags]
    return read(data, segs, mig.decode_ptr(chars, base), f"{length * width}s")[0].decode(encoding)


def compare(constants, data, segs, symbols, base):
    """The lines to print for the constants that differ or are missing."""
    problems = []
    for name, ours in constants.items():
        va = symbols.get("_" + name)
        if va is None:
            problems.append(f"MISSING {name}: not a symbol of Apple's SkyLight")
            continue
        if isinstance(ours, str):
            apple = read_cfstring(data, segs, base, va)
        else:  # Compared as bits: the declared type's sign doesn't matter.
            ours &= 0xFFFFFFFF
            (apple,) = read(data, segs, va, "<I")
        if ours != apple:
            problems.append(f"DIFFERENT {name}: ours {ours!r}, Apple's {apple!r}")
    return problems


def self_test():
    source = """macro_rules! cf_strings {
    ($($name:ident;)*) => {};
}

integers! {
    // A comment.
    kNumber: u32 = 0x12c;
    kNegative: i32 = -1;
}

cf_strings! {
    kSame;

    kOther = "com.example.other";
    kWide = "caf\u00e9";
}
"""
    constants = parse_source(source)
    assert constants == {
        "kNumber": 300, "kNegative": -1, "kSame": "kSame", "kOther": "com.example.other", "kWide": "caf\u00e9"}
    for bad in ("", "// no constants\n", 'cf_strings! {\n    kA = "a\\n";\n}\n', "integers! {\n    kB: i64 = 1;\n}\n",
                "integers! {\n    kC;\n}\n", "cf_strings! {\n    kA;\n    kA;\n}\n"):
        try:
            parse_source(bad)
        except ToolError:
            continue
        raise AssertionError(f"accepted {bad!r}")

    # One segment at `start`: two integers, then for each string its pointer, CFString and characters. The pointers
    # carry the cache's metadata in their high bits.
    base, start = 0x7FFF20000000, 0x7FFF20001000
    data, symbols = bytearray(struct.pack("<Ii", 300, -1)), {"_kNumber": start, "_kNegative": start + 4}
    for name, text, flags in (("_kSame", b"kSame", 0x7C8), ("_kOther", b"com.example.other", 0x7C8),
                              ("_kWide", "caf\u00e9".encode("utf-16-le"), 0x7D0)):
        symbols[name] = va = start + len(data)
        string, chars = ((0x0008 << 48) | (va + offset - base) for offset in (8, 40))
        data += struct.pack("<QQQQQ", string, 0, flags, chars, len(text) // CFSTRING_ENCODINGS[flags][1]) + text
    data, segs = bytes(data), [("__TEXT", start, len(data), 0, len(data))]
    assert compare(constants, data, segs, symbols, base) == []
    wrong = {"kNumber": 301, "kOther": "kOther", "kAbsent": "kAbsent", "kSame": "kSame"}
    problems = compare(wrong, data, segs, symbols, base)
    assert [line.split(":")[0] for line in problems] == ["DIFFERENT kNumber", "DIFFERENT kOther", "MISSING kAbsent"]
    try:
        compare({"kNumber": "text"}, data, segs, symbols, base)
    except ToolError:
        pass
    else:
        raise AssertionError("read an integer as a CFString")
    print("self-test passed")
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--cache", type=Path, default=mig.DEFAULT_CACHE, help="Big Sur 20G1443 dyld_shared_cache_x86_64")
    ap.add_argument("--source", type=Path, default=SOURCE, help="the Rust file that defines our constants")
    ap.add_argument("--self-test", action="store_true", help="offline test with synthetic data")
    args = ap.parse_args()
    if args.self_test:
        return self_test()
    constants = parse_source(args.source.read_text())
    base = mig.verify_cache(args.cache)
    for tool in ("ipsw", "nm"):
        if not shutil.which(tool):
            raise ToolError(f"{tool} not found on PATH")
    with tempfile.TemporaryDirectory(prefix="skylight-constants-") as tmp:
        image = mig.extract_image(args.cache, tmp)
        data = image.read_bytes()
        symbols = exported_symbols(image)
    problems = compare(constants, data, mig.parse_segments(data), symbols, base)
    print("\n".join([*problems, f"{len(constants)} checked, {len(problems)} different or missing"]))
    return 1 if problems else 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except ToolError as e:
        print(f"error: {e}", file=sys.stderr)
        sys.exit(2)
