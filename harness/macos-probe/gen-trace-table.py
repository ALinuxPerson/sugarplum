#!/usr/bin/env python3
"""Generates the X-macro table of the generic SkyLight tracer (trace/trace_generic.S).

Writes one `SP_FN(NAME, "sig")` line for every function in trace/skylight-functions-20G1443.txt
(Big Sur 20G1443 exports), except the names that already have a hand-written wrapper
(`SP_INTERPOSE(my_X, X)` in trace/trace_skylight.c): a function must be interposed exactly once.

The signature of a function comes from, in increasing priority:
  1. nothing: an empty string, the function is traced raw ("unverified"),
  2. the C ABI our own SkyLight implements, crates/skylight-ffi/src/*.rs: only functions declared
     inside `abi! { fn NAME(args) -> ret { ... } }` blocks (those ABIs were checked against the Big
     Sur binary). Stub lists and other macros are not read. A function with a parameter or return
     type this script does not know stays unverified and is named in a warning,
  3. trace/signatures.txt: hand-maintained `NAME sig` lines.

Signature string: `RET:name=kind,name=kind,...` (no arguments: `RET:`). The kinds are listed in
harness/macos-probe/README.md ("Signature kinds") and parsed by trace/trace_generic.c.

Usage: gen-trace-table.py --out FILE [--verbose] [--names F] [--signatures F] [--ffi-dir D]
                           [--wrappers F]
Python 3 standard library only. Exit status 1 on invalid input, 2 on usage errors.
"""
import argparse
import glob
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", ".."))

ARG_KINDS = {"i", "u", "x", "l", "q", "b", "h", "p", "cf", "psn", "ipt",
             "o1", "o2", "o4", "o8", "o4u", "of4", "of8", "op", "orect", "opt", "opsn",
             "f", "d", "pt", "sz", "rect"}
RET_KINDS = {"v", "i", "u", "x", "l", "q", "b", "p", "cf", "f", "d", "pt", "sz", "rect"}
IDENT = re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$")

# Rust type -> (kind as a by-value parameter or return, kind behind a `*mut` out pointer).
# The newtypes live in crates/models/src/id.rs, space.rs and display.rs (`newtype!` is
# #[repr(transparent)] over the integer in parentheses); CGEventFlags is objc2's u64 bitflags,
# Point/Rect/Size are objc2 CGPoint/CGRect/CGSize (f64 fields), Raw is `*mut c_void`.
#   ConnectionId WindowId DisplayId ContextId SurfaceId SpaceOwner  u32
#   SpaceMask                                                       u32
#   SpaceLevel DockReason                                           i32
#   SpaceId                                                         u64
#   CGEventFlags                                                    u64
#   EventKind                                                       #[repr(u32)] enum
VALUE_TYPES = {
    "i32": ("i", "o4"), "u32": ("u", "o4u"), "i64": ("l", "o8"), "u64": ("q", "op"),
    "usize": ("q", "op"), "u8": ("b", "o1"), "bool": ("b", "o1"), "u16": ("h", "o2"),
    "f32": ("f", "of4"), "f64": ("d", "of8"), "Raw": ("p", "op"),
    "ConnectionId": ("u", "o4u"), "WindowId": ("u", "o4u"), "DisplayId": ("u", "o4u"),
    "ContextId": ("u", "o4u"), "SurfaceId": ("u", "o4u"), "SpaceOwner": ("u", "o4u"),
    "SpaceMask": ("u", "o4u"), "SpaceLevel": ("i", "o4"), "DockReason": ("i", "o4"),
    "SpaceId": ("q", "op"), "CGEventFlags": ("q", "op"), "EventKind": ("u", None),
}
# By-value structs (not valid behind `*const` as `p` except through the struct kinds below).
STRUCT_TYPES = {"Point": ("pt", "opt", "ipt"), "Rect": ("rect", "orect", None),
                "Size": ("sz", None, None),
                "ProcessSerialNumber": (None, "opsn", "psn")}


def strip_comments(text):
    """Removes // and /* */ comments, keeping string and char literals intact."""
    out, i, n = [], 0, len(text)
    while i < n:
        c = text[i]
        if text.startswith("//", i):
            while i < n and text[i] != "\n":
                i += 1
        elif text.startswith("/*", i):
            depth = 1
            i += 2
            while i < n and depth:
                if text.startswith("/*", i):
                    depth += 1
                    i += 2
                elif text.startswith("*/", i):
                    depth -= 1
                    i += 2
                else:
                    i += 1
        elif c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            out.append(text[i:j + 1])
            i = j + 1
        elif c == "'" and re.match(r"'(\\.[^']*|[^\\'])'", text[i:i + 12]):
            m = re.match(r"'(\\.[^']*|[^\\'])'", text[i:i + 12])
            out.append(m.group(0))
            i += len(m.group(0))
        else:
            out.append(c)
            i += 1
    return "".join(out)


def match_close(text, i, open_c, close_c):
    """Index just past the bracket that closes the one at text[i], skipping literals."""
    depth, n = 0, len(text)
    while i < n:
        c = text[i]
        if c == '"':
            i += 1
            while i < n and text[i] != '"':
                i += 2 if text[i] == "\\" else 1
        elif c == "'":
            m = re.match(r"'(\\.[^']*|[^\\'])'", text[i:i + 12])
            if m:
                i += len(m.group(0)) - 1
        elif c == open_c:
            depth += 1
        elif c == close_c:
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    raise ValueError("unbalanced %s" % open_c)


def split_top(text, sep=","):
    parts, depth, cur = [], 0, []
    for ch in text:
        if ch in "<([":
            depth += 1
        elif ch in ">)]":
            depth -= 1
        if ch == sep and depth == 0:
            parts.append("".join(cur))
            cur = []
        else:
            cur.append(ch)
    if "".join(cur).strip():
        parts.append("".join(cur))
    return parts


def rust_functions(ffi_dir):
    """Yields (name, [(param, type)], return type or None, file) for `abi!` block functions."""
    for path in sorted(glob.glob(os.path.join(ffi_dir, "*.rs"))):
        text = strip_comments(open(path, encoding="utf-8").read())
        for m in re.finditer(r"\babi!\s*\{", text):
            start = m.end() - 1
            end = match_close(text, start, "{", "}")
            body = text[start + 1:end - 1]
            pos = 0
            while True:
                fm = re.compile(r"\bfn\s+([A-Za-z_]\w*|\$\w+)\s*\(").search(body, pos)
                if not fm:
                    break
                p_open = fm.end() - 1
                p_close = match_close(body, p_open, "(", ")")
                brace = body.index("{", p_close)
                header = body[p_close:brace].strip()
                b_close = match_close(body, brace, "{", "}")
                pos = b_close
                params = []
                for part in split_top(body[p_open + 1:p_close - 1]):
                    pname, _, ptype = part.partition(":")
                    pname = re.sub(r"^\s*mut\s+", "", pname).strip()
                    params.append((pname, " ".join(ptype.split())))
                ret = header[2:].strip() if header.startswith("->") else None
                yield fm.group(1), params, ret, os.path.basename(path)


def kind_of_type(ty, ret):
    """The kind of a Rust parameter/return type, or None when this script does not know it."""
    ty = ty.replace(" ", "")
    m = re.match(r"^\*(mut|const)(.+)$", ty)
    if m:
        if ret:
            return "p" if m.group(2) in ("c_void",) else None
        inner = m.group(2)
        if m.group(1) == "mut":
            if inner in VALUE_TYPES and VALUE_TYPES[inner][1]:
                return VALUE_TYPES[inner][1]
            if inner in STRUCT_TYPES and STRUCT_TYPES[inner][1]:
                return STRUCT_TYPES[inner][1]
            return "p" if inner == "c_void" else None
        if inner in STRUCT_TYPES and STRUCT_TYPES[inner][2]:
            return STRUCT_TYPES[inner][2]
        if inner in VALUE_TYPES or inner in ("c_char", "c_void"):
            return "p"
        return None
    if ty in VALUE_TYPES:
        return VALUE_TYPES[ty][0]
    if ty in STRUCT_TYPES and STRUCT_TYPES[ty][0]:
        return STRUCT_TYPES[ty][0]
    return None


def derive(name, params, ret):
    """The signature string for one Rust function, or (None, reason)."""
    rk = "v" if ret is None else kind_of_type(ret, True)
    if rk is None:
        return None, "return type %s" % ret
    args = []
    for index, (pname, ptype) in enumerate(params):
        if pname.strip("_") == "":
            pname = "arg%d" % index  # `_` (unused) has no name to log
        k = kind_of_type(ptype, False)
        if k is None:
            return None, "parameter %s: %s" % (pname, ptype)
        if not IDENT.match(pname):
            return None, "parameter name %r" % pname
        args.append("%s=%s" % (pname, k))
    return "%s:%s" % (rk, ",".join(args)), None


def validate_sig(sig):
    """Returns an error string or None."""
    if ":" not in sig:
        return "missing ':'"
    ret, _, rest = sig.partition(":")
    if ret not in RET_KINDS:
        return "bad return kind %r" % ret
    seen = set()
    for part in (rest.split(",") if rest else []):
        name, eq, kind = part.partition("=")
        if not eq or not IDENT.match(name):
            return "bad argument %r" % part
        if kind not in ARG_KINDS:
            return "bad kind %r for %s" % (kind, name)
        if name in seen:
            return "duplicate argument name %s" % name
        seen.add(name)
    if len(seen) > 24:
        return "more than 24 arguments"
    return None


def read_lines(path):
    with open(path, encoding="utf-8") as f:
        for no, line in enumerate(f, 1):
            line = line.split("#", 1)[0].strip()
            if line:
                yield no, line


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", required=True, help="X-macro file to write")
    ap.add_argument("--names", default=os.path.join(HERE, "trace", "skylight-functions-20G1443.txt"))
    ap.add_argument("--signatures", default=os.path.join(HERE, "trace", "signatures.txt"))
    ap.add_argument("--ffi-dir", default=os.path.join(ROOT, "crates", "skylight-ffi", "src"))
    ap.add_argument("--wrappers", default=os.path.join(HERE, "trace", "trace_skylight.c"))
    ap.add_argument("--verbose", action="store_true", help="list every derived signature")
    args = ap.parse_args()

    errors = []
    names = []
    for no, line in read_lines(args.names):
        if not IDENT.match(line):
            errors.append("%s:%d: not a C name: %r" % (args.names, no, line))
        elif line in names:
            errors.append("%s:%d: duplicate name %s" % (args.names, no, line))
        else:
            names.append(line)
    name_set = set(names)

    with open(args.wrappers, encoding="utf-8") as f:
        wrapped = set(re.findall(r"^SP_INTERPOSE\(\s*\w+\s*,\s*(\w+)\s*\)", f.read(), re.M))

    sigs, source = {}, {}
    seen_rust = {}
    for name, params, ret, fname in rust_functions(args.ffi_dir):
        if name.startswith("$"):
            continue
        if name in seen_rust:
            print("warning: %s is declared twice in the ABI (%s, %s): unverified"
                  % (name, seen_rust[name], fname), file=sys.stderr)
            sigs.pop(name, None)
            seen_rust[name] = None
            continue
        seen_rust[name] = fname
        if name not in name_set or name in wrapped:
            continue
        sig, why = derive(name, params, ret)
        if sig is None:
            print("warning: %s (%s): unverified, unknown %s" % (name, fname, why), file=sys.stderr)
            continue
        sigs[name] = sig
        source[name] = "ffi"

    seen_override = set()
    for no, line in read_lines(args.signatures):
        parts = line.split(None, 1)
        where = "%s:%d" % (args.signatures, no)
        if len(parts) != 2:
            errors.append("%s: expected 'NAME sig'" % where)
            continue
        name, sig = parts[0], parts[1].strip()
        if name not in name_set:
            errors.append("%s: %s is not in the names list" % (where, name))
        elif name in wrapped:
            errors.append("%s: %s has a hand-written wrapper" % (where, name))
        if name in seen_override:
            errors.append("%s: duplicate %s" % (where, name))
        seen_override.add(name)
        bad = validate_sig(sig)
        if bad:
            errors.append("%s: %s: %s" % (where, name, bad))
            continue
        sigs[name] = sig
        source[name] = "signatures.txt"

    for name, sig in sigs.items():
        bad = validate_sig(sig)
        if bad:
            errors.append("derived signature of %s is invalid: %s (%s)" % (name, bad, sig))
    if errors:
        for e in errors:
            print("error: " + e, file=sys.stderr)
        return 1

    typed = unverified = excluded = 0
    lines = [
        "// Generated by harness/macos-probe/gen-trace-table.py: do not edit.",
        "// SP_FN(NAME, \"sig\"): empty signature = unverified (traced raw).",
    ]
    for name in names:
        if name in wrapped:
            excluded += 1
            continue
        sig = sigs.get(name, "")
        if sig:
            typed += 1
            if args.verbose:
                print("%-48s %s  [%s]" % (name, sig, source[name]))
        else:
            unverified += 1
        lines.append('SP_FN(%s, "%s")' % (name, sig))
    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    with open(args.out, "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n")
    print("gen-trace-table: %d names: %d typed, %d unverified, %d hand-written excluded (%d in table)"
          % (len(names), typed, unverified, excluded, typed + unverified))
    return 0


if __name__ == "__main__":
    sys.exit(main())
