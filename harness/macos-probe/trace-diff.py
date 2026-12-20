#!/usr/bin/env python3
"""Compares two traces written by libsugarplum-trace.dylib (JSON lines), for example the same app
traced on the Big Sur VM and on Darling.

  trace-diff.py A B [--label-a bigsur] [--label-b darling] [--proc NAME] [--json] ...
  trace-diff.py --self-test

A and B are each a .jsonl file or a directory of <procname>-<pid>.jsonl files; with --proc NAME the
directory's NAME-<pid>.jsonl is used, without it the largest file. Which file was taken is printed.

Records are sorted by "ns"; "_trace_*" records are not calls, but "_trace_counts" (cumulative, written
periodically and at exit: the last one wins) supplies the true call totals (functions capped by SUGARPLUM_HARNESS_TRACE_MAX_CALLS are listed). Sections:
  1. functions only one side calls, with counts
  2. functions both call whose counts differ by at least --count-ratio (default 2.0)
  3. return values: per function the distribution of normalized values, when the sets differ
  4. arguments (typed records) and "out" values, the same way; --max-values per side (default 8)
  5. per function, the two call sequences (arguments, return, out) aligned with difflib; the first
     --max-mismatches (default 5) unmatched calls of each side with their ns offset from trace start
  6. the order of each side's first call of each function, as a unified diff

Normalization: hex strings >= 0x100000000 become "ptr" (0 stays 0); arguments and out values named
cid wid rel_wid sid psn pid ctx context txn (more with --volatile NAME) become a per-trace ordinal
of first appearance (wid#1), rel_wid sharing wid's numbers and context sharing ctx's, so two systems
that number differently still align; "<arg>_desc" siblings are ignored. The returns of
SLSMainConnectionID and _SLSDefaultConnection count as cid. A "raw" record (an unverified function)
has no typed arguments: they are not compared unless both sides are raw and --raw-args is given,
and its return is its low 32 bits read as a signed integer (an address-like value is "ptr"); such
functions are flagged (raw). --only FN[,FN] and --ignore FN[,FN] restrict the functions.

Output is text, or one JSON document with --json. Exit status 0 whether or not there are
differences, 2 for usage errors or unreadable input. Python 3 standard library only.
"""
import argparse
import collections
import difflib
import glob
import json
import os
import re
import sys
import tempfile

VOLATILE = ["cid", "wid", "rel_wid", "sid", "psn", "pid", "ctx", "context", "txn"]
ALIAS = {"rel_wid": "wid", "context": "ctx"}
RET_VOLATILE = {"SLSMainConnectionID": "cid", "_SLSDefaultConnection": "cid"}
HEX = re.compile(r"^0x[0-9a-fA-F]+$")
ADDRESS = 0x100000000


class InputError(Exception):
    pass


# ---------------------------------------------------------------- loading

def pick_file(path, proc):
    """Returns (file, note) for a .jsonl file or a directory."""
    if os.path.isfile(path):
        return path, None
    if not os.path.isdir(path):
        raise InputError("%s: no such file or directory" % path)
    pattern = "%s-*.jsonl" % proc if proc else "*.jsonl"
    files = glob.glob(os.path.join(path, pattern))
    if proc:  # "NAME-<pid>.jsonl" only, not "NAME-other-<pid>.jsonl"
        files = [f for f in files if re.fullmatch(re.escape(proc) + r"-\d+\.jsonl", os.path.basename(f))]
    if not files:
        raise InputError("%s: no %s" % (path, pattern))
    files.sort(key=lambda f: (os.path.getsize(f), f), reverse=True)
    note = None
    if len(files) > 1:
        note = "%d candidate files, took the largest" % len(files)
    return files[0], note


def load_records(path):
    records, bad = [], 0
    try:
        with open(path, encoding="utf-8", errors="replace") as f:
            for line in f:
                line = line.strip()
                if not line:
                    continue
                try:
                    r = json.loads(line)
                except ValueError:
                    bad += 1
                    continue
                if isinstance(r, dict) and "fn" in r:
                    records.append(r)
                else:
                    bad += 1
    except OSError as e:
        raise InputError("%s: %s" % (path, e))
    return records, bad


# ---------------------------------------------------------------- normalization

class Normalizer:
    def __init__(self, volatile):
        self.volatile = set(volatile)
        self.ordinals = {}

    def ordinal(self, name, value):
        space = ALIAS.get(name, name)
        table = self.ordinals.setdefault(space, {})
        key = json.dumps(value, sort_keys=True)
        if key not in table:
            table[key] = len(table) + 1
        return "%s#%d" % (space, table[key])

    def plain(self, v):
        if isinstance(v, str):
            if HEX.match(v):
                n = int(v, 16)
                return "ptr" if n >= ADDRESS else (0 if n == 0 else v)
            return v
        if isinstance(v, dict):
            return {k: self.plain(x) for k, x in v.items() if not k.endswith("_desc")}
        if isinstance(v, list):
            return [self.plain(x) for x in v]
        return v

    def value(self, name, v):
        if name in self.volatile and v not in (0, None, "0x0"):
            return self.ordinal(name, v)
        return self.plain(v)

    def ret(self, fn, v, raw):
        if fn in RET_VOLATILE and v not in (0, None, "0x0") and not raw:
            return self.ordinal(RET_VOLATILE[fn], v)
        if raw and isinstance(v, str) and HEX.match(v):
            n = int(v, 16)
            if n >= ADDRESS and not (n >> 32) == 0xFFFFFFFF:
                return "ptr"
            n &= 0xFFFFFFFF
            return n - (1 << 32) if n >= 1 << 31 else n
        return self.plain(v)


class Side:
    """One loaded trace: records sorted by ns, normalized, with per-function statistics."""

    def __init__(self, records, volatile):
        self.t0 = min((r.get("ns", 0) for r in records), default=0)
        self.counts = {}
        self.capped = {}
        counts_ns = -1
        calls = []
        for r in records:
            fn = r["fn"]
            if fn == "_trace_counts":
                # Cumulative records (periodic and at exit): the last one wins.
                if r.get("ns", 0) >= counts_ns:
                    counts_ns = r.get("ns", 0)
                    self.counts = dict(r.get("args", {}).get("counts", {}))
            elif fn == "_trace_capped":
                args = r.get("args", {})
                self.capped[args.get("fn")] = args.get("max")
            elif not fn.startswith("_trace_"):
                calls.append(r)
        calls.sort(key=lambda r: r.get("ns", 0))
        norm = Normalizer(volatile)
        self.calls = collections.OrderedDict()
        for r in calls:
            raw = bool(r.get("raw"))
            args = r.get("args", {})
            n = {
                "fn": r["fn"], "raw": raw, "ns": r.get("ns", 0) - self.t0,
                "args": {k: norm.value(k, v) for k, v in args.items() if not k.endswith("_desc")},
                "out": {k: norm.value(k, v) for k, v in (r.get("out") or {}).items()},
                "ret": norm.ret(r["fn"], r.get("ret"), raw),
            }
            self.calls.setdefault(r["fn"], []).append(n)

    def total(self, fn):
        return max(self.counts.get(fn, 0), len(self.calls.get(fn, [])))

    def functions(self):
        names = set(self.calls) | {k for k, v in self.counts.items() if v}
        return names

    def is_raw(self, fn):
        return any(c["raw"] for c in self.calls.get(fn, []))


# ---------------------------------------------------------------- analysis

def dump(v):
    return json.dumps(v, sort_keys=True, separators=(",", ":"))


def distribution(values):
    c = collections.Counter(dump(v) for v in values)
    return c


def call_key(call, with_args):
    parts = {"ret": call["ret"]}
    if with_args:
        parts["args"] = call["args"]
        parts["out"] = call["out"]
    return dump(parts)


def analyze(a, b, opts):
    only = set(opts.only or [])
    ignore = set(opts.ignore or [])

    def wanted(fn):
        return (not only or fn in only) and fn not in ignore

    fa, fb = {f for f in a.functions() if wanted(f)}, {f for f in b.functions() if wanted(f)}
    out = {"only_a": [], "only_b": [], "count_differences": [], "returns": [], "arguments": [],
           "mismatches": [], "order_diff": [], "capped": {"a": a.capped, "b": b.capped}}
    for fn in sorted(fa - fb):
        out["only_a"].append({"fn": fn, "calls": a.total(fn)})
    for fn in sorted(fb - fa):
        out["only_b"].append({"fn": fn, "calls": b.total(fn)})
    common = sorted(fa & fb)
    for fn in common:
        ca, cb = a.total(fn), b.total(fn)
        ratio = max(ca, cb) / max(1, min(ca, cb))
        if ratio >= opts.count_ratio:
            out["count_differences"].append({"fn": fn, "a": ca, "b": cb, "ratio": round(ratio, 2)})
    out["count_differences"].sort(key=lambda d: -d["ratio"])

    for fn in common:
        la, lb = a.calls.get(fn, []), b.calls.get(fn, [])
        if not la or not lb:
            continue
        raw_a, raw_b = a.is_raw(fn), b.is_raw(fn)
        flag = [s for s, r in (("a", raw_a), ("b", raw_b)) if r]
        with_args = not (raw_a or raw_b) or (raw_a and raw_b and opts.raw_args)
        # 3. returns
        da, db = distribution(c["ret"] for c in la), distribution(c["ret"] for c in lb)
        if set(da) != set(db):
            out["returns"].append({"fn": fn, "raw": flag, "a": dict(da.most_common(opts.max_values)),
                                   "b": dict(db.most_common(opts.max_values))})
        # 4. arguments and out values
        if with_args:
            for section in ("args", "out"):
                names = []
                for c in la + lb:
                    for k in c[section]:
                        if k not in names:
                            names.append(k)
                for k in names:
                    va = [c[section][k] for c in la if k in c[section]]
                    vb = [c[section][k] for c in lb if k in c[section]]
                    if not va or not vb:
                        continue
                    xa, xb = distribution(va), distribution(vb)
                    if set(xa) != set(xb):
                        out["arguments"].append({
                            "fn": fn, "name": k if section == "args" else "out." + k, "raw": flag,
                            "a": dict(xa.most_common(opts.max_values)),
                            "b": dict(xb.most_common(opts.max_values))})
        # 5. alignment
        ka, kb = [call_key(c, with_args) for c in la], [call_key(c, with_args) for c in lb]
        sm = difflib.SequenceMatcher(None, ka, kb, autojunk=False)
        miss_a, miss_b = [], []
        for tag, i1, i2, j1, j2 in sm.get_opcodes():
            if tag in ("replace", "delete"):
                miss_a.extend(la[i1:i2])
            if tag in ("replace", "insert"):
                miss_b.extend(lb[j1:j2])
        if miss_a or miss_b:
            def brief(c):
                d = {"ns": c["ns"], "ret": c["ret"]}
                if with_args:
                    d["args"] = c["args"]
                    if c["out"]:
                        d["out"] = c["out"]
                return d
            out["mismatches"].append({
                "fn": fn, "raw": flag, "calls_a": len(la), "calls_b": len(lb),
                "unmatched_a": len(miss_a), "unmatched_b": len(miss_b),
                "a": [brief(c) for c in miss_a[:opts.max_mismatches]],
                "b": [brief(c) for c in miss_b[:opts.max_mismatches]]})
    out["mismatches"].sort(key=lambda m: -(m["unmatched_a"] + m["unmatched_b"]))

    def first_order(side, names):
        seen = [fn for fn in side.calls if fn in names]
        return seen
    oa, ob = first_order(a, fa), first_order(b, fb)
    out["order_diff"] = list(difflib.unified_diff(oa, ob, "a", "b", lineterm="", n=2))
    return out


# ---------------------------------------------------------------- output

def fmt_dist(d):
    return ", ".join("%s x%d" % (k, n) for k, n in d.items()) or "-"


def render_text(rep, opts, sources):
    lines = []
    la, lb = opts.label_a, opts.label_b
    for label, (path, note, bad) in zip((la, lb), sources):
        extra = ["; " + note] if note else []
        lines.append("%s: %s%s%s" % (label, path, "".join(extra), " (%d unreadable lines)" % bad if bad else ""))
    for label, capped in ((la, rep["capped"]["a"]), (lb, rep["capped"]["b"])):
        if capped:
            lines.append("%s capped at the per-function log limit: %s (counts below are the true totals)"
                         % (label, ", ".join("%s (max %s)" % kv for kv in sorted(capped.items()))))
    lines.append("")

    def raw_note(r):
        names = {"a": la, "b": lb}
        return " (raw: %s)" % ",".join(names[x] for x in r["raw"]) if r.get("raw") else ""

    lines.append("== 1. functions only one side calls")
    for key, label in (("only_a", la), ("only_b", lb)):
        for d in rep[key]:
            lines.append("  only %s: %s x%d" % (label, d["fn"], d["calls"]))
    if not rep["only_a"] and not rep["only_b"]:
        lines.append("  none")
    lines.append("== 2. call counts differ (ratio >= %s)" % opts.count_ratio)
    for d in rep["count_differences"]:
        lines.append("  %s: %s %d, %s %d (x%s)" % (d["fn"], la, d["a"], lb, d["b"], d["ratio"]))
    if not rep["count_differences"]:
        lines.append("  none")
    lines.append("== 3. return values")
    for d in rep["returns"]:
        lines.append("  %s%s\n    %s: %s\n    %s: %s" % (d["fn"], raw_note(d), la, fmt_dist(d["a"]), lb, fmt_dist(d["b"])))
    if not rep["returns"]:
        lines.append("  same sets")
    lines.append("== 4. arguments and out values")
    for d in rep["arguments"]:
        lines.append("  %s %s%s\n    %s: %s\n    %s: %s" % (d["fn"], d["name"], raw_note(d), la, fmt_dist(d["a"]), lb, fmt_dist(d["b"])))
    if not rep["arguments"]:
        lines.append("  same sets")
    lines.append("== 5. call sequences (first unmatched calls)")
    for m in rep["mismatches"]:
        lines.append("  %s%s: %s %d calls (%d unmatched), %s %d calls (%d unmatched)" % (
            m["fn"], raw_note(m), la, m["calls_a"], m["unmatched_a"], lb, m["calls_b"], m["unmatched_b"]))
        for label, key in ((la, "a"), (lb, "b")):
            for c in m[key]:
                lines.append("    %s +%dns %s" % (label, c["ns"], dump({k: v for k, v in c.items() if k != "ns"})))
    if not rep["mismatches"]:
        lines.append("  all sequences match")
    lines.append("== 6. order of first calls (a = %s, b = %s)" % (la, lb))
    lines.extend("  " + l for l in rep["order_diff"][:opts.max_order_lines])
    if len(rep["order_diff"]) > opts.max_order_lines:
        lines.append("  ... %d more lines" % (len(rep["order_diff"]) - opts.max_order_lines))
    if not rep["order_diff"]:
        lines.append("  same order")
    return "\n".join(lines) + "\n"


# ---------------------------------------------------------------- self test

def rec(ns, fn, args=None, ret=None, **extra):
    r = {"ns": ns, "ms": 0, "pid": 1, "tid": 1, "fn": fn, "args": args or {}, "ret": ret}
    r.update(extra)
    return r


def self_test():
    problems = []

    def expect(cond, what):
        if not cond:
            problems.append(what)

    base = dict(label_a="a", label_b="b", count_ratio=2.0, max_values=8, max_mismatches=5,
                max_order_lines=100, raw_args=False, only=None, ignore=None)

    def opts(**kw):
        return argparse.Namespace(**{**base, **kw})

    A = [
        rec(100, "_trace_loaded"),
        rec(110, "OnlyA", {"x": 1}, 0),
        rec(120, "Both", {"cid": 11, "wid": 500, "mode": 1, "p": "0x7ffd12345678", "p_desc": "x"}, 0),
        rec(130, "Both", {"cid": 11, "wid": 501, "mode": 2, "p": "0x7ffd12345680"}, 0),
        rec(140, "Ret", {"a": 1}, 0),
        rec(150, "Many", {"n": 1}, 0),
        rec(160, "Out", {"cid": 11}, 0, out={"wid": 900, "n": 3}),
        rec(170, "Rawfn", {"a0": "0x1"}, "0x1", raw=True),
        rec(180, "Seq", {"i": 1}, 0), rec(181, "Seq", {"i": 2}, 0), rec(182, "Seq", {"i": 3}, 0),
        rec(185, "_trace_counts", {"counts": {"Many": 10, "Both": 1}}),
        rec(190, "_trace_counts", {"counts": {"Many": 40, "Both": 2}}),
        rec(186, "_trace_counts", {"counts": {"Many": 20, "Both": 2}}),
        rec(191, "_trace_capped", {"fn": "Many", "max": 1}),
    ]
    B = [
        rec(5000, "_trace_loaded"),
        rec(5010, "OnlyB", {"x": 1}, 1),
        rec(5020, "Both", {"cid": 77, "wid": 90, "mode": 1, "p": "0x100001000"}, 0),
        rec(5030, "Both", {"cid": 77, "wid": 91, "mode": 3, "p": "0x100001008"}, 0),
        rec(5040, "Ret", {"a": 1}, -1),
        rec(5050, "Many", {"n": 1}, 0),
        rec(5060, "Out", {"cid": 77}, 0, out={"wid": 40, "n": 4}),
        rec(5070, "Rawfn", {"a0": "0x9"}, "0xffffffff00000001", raw=True),
        rec(5080, "Seq", {"i": 1}, 0), rec(5082, "Seq", {"i": 3}, 0), rec(5083, "Seq", {"i": 4}, 0),
    ]
    rep = analyze(Side(A, VOLATILE), Side(B, VOLATILE), opts())
    expect([d["fn"] for d in rep["only_a"]] == ["OnlyA"] and [d["fn"] for d in rep["only_b"]] == ["OnlyB"],
           "section 1: %s %s" % (rep["only_a"], rep["only_b"]))
    expect(rep["count_differences"] and rep["count_differences"][0]["fn"] == "Many" and
           rep["count_differences"][0]["a"] == 40, "section 2: %s" % rep["count_differences"])
    expect(rep["capped"]["a"] == {"Many": 1}, "capped: %s" % rep["capped"])
    expect([d["fn"] for d in rep["returns"]] == ["Ret"], "section 3: %s" % rep["returns"])
    expect(not any(d["fn"] == "Both" for d in rep["returns"]), "Both returns equal")
    names = {(d["fn"], d["name"]) for d in rep["arguments"]}
    expect(("Both", "mode") in names, "section 4 finds the differing mode: %s" % names)
    expect(not any(n[1] in ("cid", "wid", "p", "p_desc") for n in names if n[0] == "Both"),
           "ids and pointers are normalized: %s" % names)
    expect(("Out", "out.n") in names and ("Out", "out.wid") not in names, "out values: %s" % names)
    expect(not any(n[0] == "Rawfn" for n in names), "raw args are not compared")
    raw = [d for d in rep["returns"] if d["fn"] == "Rawfn"]
    expect(not raw, "raw returns 1 and 0xffffffff00000001 are both 1 (low 32 bits; the second is address-like): %s" % raw)
    seq = [m for m in rep["mismatches"] if m["fn"] == "Seq"]
    expect(seq and seq[0]["unmatched_a"] == 1 and seq[0]["unmatched_b"] == 1, "section 5: %s" % seq)
    expect(seq and seq[0]["a"][0]["args"] == {"i": 2} and seq[0]["a"][0]["ns"] == 81,
           "section 5 first unmatched, ns offset from the trace start (181 - 100 ns): %s" % seq)
    expect(rep["order_diff"] and any(l.startswith("-OnlyA") for l in rep["order_diff"]) and
           any(l.startswith("+OnlyB") for l in rep["order_diff"]), "section 6: %s" % rep["order_diff"])
    text = render_text(rep, opts(), [("A", None, 0), ("B", "2 candidate files, took the largest", 0)])
    expect("only a: OnlyA" in text and "== 6." in text and "took the largest" in text, "text report")
    json.dumps(rep)

    # --only / --ignore
    rep2 = analyze(Side(A, VOLATILE), Side(B, VOLATILE), opts(only=["Ret"]))
    expect(not rep2["only_a"] and [d["fn"] for d in rep2["returns"]] == ["Ret"], "--only")
    rep3 = analyze(Side(A, VOLATILE), Side(B, VOLATILE), opts(ignore=["Ret", "Seq"]))
    expect(not any(d["fn"] == "Ret" for d in rep3["returns"]) and
           not any(m["fn"] == "Seq" for m in rep3["mismatches"]), "--ignore")

    # ordinals: same sequence of ids with different numbering gives no argument difference
    X = [rec(1, "F", {"wid": 7}, 0), rec(2, "F", {"wid": 8}, 0), rec(3, "F", {"wid": 7}, 0)]
    Y = [rec(1, "F", {"wid": 70}, 0), rec(2, "F", {"wid": 80}, 0), rec(3, "F", {"wid": 70}, 0)]
    rep4 = analyze(Side(X, VOLATILE), Side(Y, VOLATILE), opts())
    expect(not rep4["arguments"] and not rep4["mismatches"], "ordinals align: %s" % rep4)
    Z = [rec(1, "F", {"wid": 70}, 0), rec(2, "F", {"wid": 70}, 0), rec(3, "F", {"wid": 80}, 0)]
    rep5 = analyze(Side(X, VOLATILE), Side(Z, VOLATILE), opts())
    expect(rep5["mismatches"], "ordinals reveal a different pattern")
    # typed on one side, raw on the other: compared by return only
    T = [rec(1, "G", {"a": 5}, 3)]
    R = [rec(1, "G", {"a0": "0x5"}, "0x3", raw=True)]
    rep6 = analyze(Side(T, VOLATILE), Side(R, VOLATILE), opts())
    expect(not rep6["returns"] and not rep6["arguments"] and not rep6["mismatches"], "typed vs raw: %s" % rep6)
    R2 = [rec(1, "G", {"a0": "0x5"}, "0x4", raw=True)]
    rep7 = analyze(Side(T, VOLATILE), Side(R2, VOLATILE), opts())
    expect(rep7["returns"] and rep7["returns"][0]["raw"] == ["b"], "raw flag: %s" % rep7["returns"])
    rep8 = analyze(Side([rec(1, "H", {"a0": "0x1"}, "0x0", raw=True)], VOLATILE),
                   Side([rec(1, "H", {"a0": "0x2"}, "0x0", raw=True)], VOLATILE), opts(raw_args=True))
    expect(rep8["arguments"] and rep8["arguments"][0]["name"] == "a0", "--raw-args: %s" % rep8["arguments"])

    # loading: a directory picks the largest file, --proc picks NAME-<pid>.jsonl
    with tempfile.TemporaryDirectory() as d:
        for name, n in (("app-1.jsonl", 1), ("app-2.jsonl", 3), ("other-3.jsonl", 9), ("app-x-4.jsonl", 20)):
            with open(os.path.join(d, name), "w") as f:
                for i in range(n):
                    f.write(json.dumps(rec(i, "F", {}, 0)) + "\n")
                f.write("not json\n")
        path, note = pick_file(d, None)
        expect(os.path.basename(path) == "app-x-4.jsonl" and note, "largest file: %s" % path)
        path, note = pick_file(d, "app")
        expect(os.path.basename(path) == "app-2.jsonl" and note, "--proc: %s" % path)
        recs, bad = load_records(path)
        expect(len(recs) == 3 and bad == 1, "bad lines counted")
        try:
            pick_file(d, "nothing")
            expect(False, "missing --proc must fail")
        except InputError:
            pass
        try:
            pick_file(os.path.join(d, "missing"), None)
            expect(False, "missing path must fail")
        except InputError:
            pass

    for p in problems:
        print("self-test FAIL: " + p, file=sys.stderr)
    if problems:
        return 1
    print("trace-diff self-test: all checks passed")
    return 0


# ---------------------------------------------------------------- main

def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("a", nargs="?", help="trace A: .jsonl file or directory")
    ap.add_argument("b", nargs="?", help="trace B: .jsonl file or directory")
    ap.add_argument("--label-a", default="bigsur")
    ap.add_argument("--label-b", default="darling")
    ap.add_argument("--proc", help="process name: use NAME-<pid>.jsonl from a directory")
    ap.add_argument("--json", action="store_true", help="print one JSON document")
    ap.add_argument("--count-ratio", type=float, default=2.0)
    ap.add_argument("--max-values", type=int, default=8)
    ap.add_argument("--max-mismatches", type=int, default=5)
    ap.add_argument("--max-order-lines", type=int, default=80, help="lines of the section 6 diff to print")
    ap.add_argument("--volatile", action="append", default=[], metavar="NAME",
                    help="more argument names replaced by ordinals (repeatable)")
    ap.add_argument("--raw-args", action="store_true", help="compare a0..a5 of raw records when both sides are raw")
    ap.add_argument("--only", type=lambda s: s.split(","), metavar="FN[,FN]")
    ap.add_argument("--ignore", type=lambda s: s.split(","), metavar="FN[,FN]")
    ap.add_argument("--self-test", action="store_true")
    opts = ap.parse_args()
    if opts.self_test:
        return self_test()
    if not opts.a or not opts.b:
        ap.error("two traces are required")
    try:
        sources, sides = [], []
        for path in (opts.a, opts.b):
            f, note = pick_file(path, opts.proc)
            records, bad = load_records(f)
            sources.append((f, note, bad))
            sides.append(Side(records, VOLATILE + opts.volatile))
    except InputError as e:
        print("trace-diff: %s" % e, file=sys.stderr)
        return 2
    rep = analyze(sides[0], sides[1], opts)
    if opts.json:
        rep["a"] = {"label": opts.label_a, "file": sources[0][0], "note": sources[0][1]}
        rep["b"] = {"label": opts.label_b, "file": sources[1][0], "note": sources[1][1]}
        print(json.dumps(rep, indent=2, sort_keys=True))
    else:
        sys.stdout.write(render_text(rep, opts, sources))
    return 0


if __name__ == "__main__":
    sys.exit(main())
