#!/usr/bin/env python3
"""Checks the JSONL written by the test tracer runs of harness/macos-probe/test.sh.

Usage: check_trace.py --full DIR --cap DIR --filter DIR --unlimited DIR --sudden DIR
Each DIR holds the test_main-<pid>.jsonl of one run (see test.sh for the tracer settings).
Exits 1 and prints every mismatch when a check fails.
"""
import argparse
import glob
import json
import sys

failures = []


def check(cond, msg):
    if not cond:
        failures.append(msg)
        print("FAIL: " + msg, file=sys.stderr)


def load(directory):
    files = glob.glob(directory + "/test_main-*.jsonl")
    check(len(files) == 1, "%s: expected one test_main trace, got %s" % (directory, files))
    records = []
    for line in open(files[0]):
        records.append(json.loads(line))
    return records


def by_fn(records):
    out = {}
    for r in records:
        out.setdefault(r["fn"], []).append(r)
    return out


def one(records, fn):
    got = by_fn(records).get(fn, [])
    check(len(got) == 1, "%s: expected one record, got %d" % (fn, len(got)))
    return got[0] if got else {"args": {}, "ret": None}


def counts_of(records):
    c = [r for r in records if r["fn"] == "_trace_counts"]
    check(len(c) == 1, "expected one _trace_counts record, got %d" % len(c))
    return c[0]["args"]["counts"] if c else {}


def check_full(records):
    first = records[0]
    check(first["fn"] == "_trace_loaded", "first record is _trace_loaded")
    check(first["args"]["max_calls"] == 10000 and first["args"]["skip"] is None, "_trace_loaded settings")
    check(first.get("dir", "").endswith("/full"), "_trace_loaded dir is the trace directory")
    for r in records:
        for key in ("ns", "ms", "pid", "tid", "fn", "args"):
            check(key in r, "%s lacks %s" % (r["fn"], key))
    fns = by_fn(records)

    r = fns["fk_six"][0]
    check(r["args"] == dict(a=1, b=2, c=3, d=4, e=5, f=6) and r["ret"] == 91, "fk_six %s" % r)
    check(isinstance(r.get("dur"), int) and r["dur"] >= 0, "fk_six dur")
    check(len(fns["fk_six"]) == 3, "fk_six is called by main, call_preserve and the callback: %d" % len(fns["fk_six"]))
    first_six = fns["fk_six"][0]
    check(first_six["args"]["a"] == 1 and first_six["ret"] == 91, "fk_six first call")

    r = one(records, "fk_ten")
    check(r["args"] == dict(a=1, b=-2, c=3, d=4, e=5, f=0x100000006, g=7, h=-8, i=9, j=1234567890123), "fk_ten args %s" % r["args"])
    want = 1 + 2 * -2 + 3 * 3 + 4 * 4 + 5 * 5 + 6 * 0x100000006 + 7 * 7 + 8 * -8 + 9 * 9 + 10 * 1234567890123
    check(r["ret"] == want, "fk_ten ret")

    r = one(records, "fk_mixed")
    check(r["args"] == dict(a=3, f=1.5, d=2.25, l=-40, b=200, f2=0.5, h=65535), "fk_mixed args %s" % r["args"])
    check(r["ret"] == 3 + 3 + 6.75 - 160 + 1000 + 3 + 7 * 65535, "fk_mixed ret")

    r = one(records, "fk_big")
    check(r.get("raw") is True and set(r["args"]) == {"a0", "a1", "a2", "a3", "a4", "a5"}, "fk_big raw %s" % r)
    want_big = sum((100 + i) * (i + 1) for i in range(16))
    check(int(r["ret"], 16) & 0xFFFFFFFF == want_big & 0xFFFFFFFF, "fk_big ret %s" % r["ret"])

    r = one(records, "fk_geom")
    check(r["args"] == {"p": {"x": 1.5, "y": 2.5}, "r": {"x": 10, "y": 20, "w": 30, "h": 40}}, "fk_geom args %s" % r["args"])
    check(r["ret"] == {"x": 111.5, "y": 162.5}, "fk_geom ret %s" % r["ret"])

    r = one(records, "fk_rect_ret")
    check(r["args"] == {"a": 5} and r["ret"] == {"x": 5, "y": 6, "w": 7, "h": 8}, "fk_rect_ret %s" % r)

    out_a = fns["fk_out_a"]
    check(len(out_a) == 2, "fk_out_a called twice")
    r = out_a[0]
    check(r["ret"] == 7 and all(r["args"][k].startswith("0x") for k in "abcdef"), "fk_out_a args %s" % r["args"])
    check(r["out"] == dict(a=-5, b=4000000000, c=-56, d=-9000000000000, e=1.5, f=2.25), "fk_out_a out %s" % r["out"])
    check(out_a[1]["args"]["e"] == "0x0" and "e" not in out_a[1]["out"] and out_a[1]["out"]["a"] == -5,
          "fk_out_a with NULL outputs %s" % out_a[1])

    r = one(records, "fk_out_b")
    check(r["out"] == {"r": {"x": 1, "y": 2, "w": 3, "h": 4}, "pt": {"x": 5.5, "y": 6.5},
                       "psn": {"hi": 7, "lo": 8}, "pp": "0x123456789abc", "sh": -300}, "fk_out_b out %s" % r["out"])

    r = one(records, "fk_var")
    check(r["args"] == {"n": 3} and r["ret"] == 65, "fk_var %s" % r)

    r = one(records, "fk_cf")
    check(r["args"]["s"] == "hello" and "s_desc" in r["args"], "fk_cf args %s" % r["args"])
    check(r["ret"] == "<hello>", "fk_cf ret %s" % r["ret"])

    psn = fns["fk_psn"]
    check(len(psn) == 2, "fk_psn called twice")
    check(psn[0]["args"] == {"p": {"hi": 3, "lo": 4}, "pt": {"x": 5, "y": 6}} and psn[0]["ret"] == 39, "fk_psn %s" % psn[0])
    check(psn[1]["args"] == {"p": None, "pt": {"x": 5, "y": 6}} and psn[1]["ret"] == -1, "fk_psn NULL %s" % psn[1])

    # Nesting: the callback's calls are logged before (and inside the time span of) fk_callback.
    cb = one(records, "fk_callback")
    check(cb["args"]["v"] == 2 and cb["ret"] == 44, "fk_callback %s" % cb)
    nested_six = fns["fk_six"][2]
    nested_deep = one(records, "fk_deep")
    check(nested_six["ns"] >= cb["ns"] and nested_deep["ns"] >= cb["ns"], "nested calls start after fk_callback")
    check(records.index(nested_six) < records.index(cb) and records.index(nested_deep) < records.index(cb),
          "nested records are written before the outer one")
    check(nested_six["ns"] + nested_six["dur"] <= cb["ns"] + cb["dur"], "nested call ends inside fk_callback")
    check(nested_six["args"]["a"] == 2 and nested_deep["args"] == {"a": 2} and nested_deep["ret"] == 1, "nested values")

    r = one(records, "fk_raw")
    check(r.get("raw") is True and r["args"]["a0"] == "0x12345678" and r["args"]["a1"] == "0x4" and r["args"]["a2"] == "0x5",
          "fk_raw args %s" % r["args"])
    check(r["ret"] == "0x%x" % ((0x12345678 << 32) + 45), "fk_raw ret %s" % r["ret"])

    r = one(records, "fk_dbl")
    check(r["args"] == {"x": 1.25} and r["ret"] == 2.5, "fk_dbl %s" % r)
    u8 = fns["fk_u8"]
    check([x["ret"] for x in u8] == [0, 2] and [x["args"]["a"] for x in u8] == [255, 1], "fk_u8 %s" % u8)
    r = one(records, "fk_sz")
    check(r["args"] == {"s": {"w": 10, "h": 20}} and r["ret"] == {"w": 11, "h": 22}, "fk_sz %s" % r)
    r = one(records, "fk_x9")
    check(r["args"] == {k: float(i + 1) for i, k in enumerate("abcdefghi")} and r["ret"] == 285, "fk_x9 %s" % r)
    r = one(records, "fk_ptstack")
    check(r["args"]["p"] == {"x": 8, "y": 9} and r["args"]["g"] == 7 and r["ret"] == 285, "fk_ptstack %s" % r)

    check(len(fns["fk_count"]) == 25, "unlimited by default: 25 fk_count records, got %d" % len(fns["fk_count"]))
    check(len(fns["fk_thr"]) == 200 and all(x.get("raw") for x in fns["fk_thr"]), "fk_thr 200 raw records")
    check("fk_absent" not in fns and "fk_absent_other" not in fns, "absent functions are not logged")
    check("_trace_capped" not in fns, "no cap reached")

    # Backtrace: BACKTRACE=3, the first frame is the caller of the traced function.
    for r in fns["fk_six"][:1] + fns["fk_ten"]:
        bt = r.get("bt")
        check(bt and bt[0].startswith("test_main`") or (bt and bt[0].startswith("test_main+")), "bt first frame is the executable: %s" % bt)
        check(bt and len(bt) <= 3, "bt length %s" % bt)
    nested_bt = nested_six["bt"][0]
    check(nested_bt.startswith("test_main`callback"), "nested bt first frame is the callback: %s" % nested_bt)
    check("libspfake.dylib`fk_callback" in nested_six["bt"][1], "nested bt second frame is fk_callback: %s" % nested_six["bt"])

    counts = counts_of(records)
    check(counts.get("fk_six") == 3 and counts.get("fk_count") == 25 and counts.get("fk_thr") == 200
          and counts.get("fk_ten") == 1 and "fk_absent" not in counts, "counts %s" % counts)
    check(records[-1]["fn"] == "_trace_counts", "_trace_counts is last")


def check_cap(records):
    fns = by_fn(records)
    check(len(fns["fk_count"]) == 5, "cap 5: fk_count records %d" % len(fns["fk_count"]))
    check(len(fns["fk_thr"]) == 5, "cap 5: fk_thr records %d" % len(fns["fk_thr"]))
    capped = fns.get("_trace_capped", [])
    check(sorted(c["args"]["fn"] for c in capped) == ["fk_count", "fk_thr"], "cap records %s" % capped)
    check(all(c["args"]["max"] == 5 and "ns" in c and "pid" in c for c in capped), "cap record fields")
    counts = counts_of(records)
    check(counts.get("fk_count") == 25 and counts.get("fk_thr") == 200, "counts keep counting: %s" % counts)
    check(len(fns["fk_six"]) == 3, "functions below the cap are unaffected")


def check_filter(records):
    fns = by_fn(records)
    logged = sorted(k for k in fns if not k.startswith("_trace"))
    check(logged == ["fk_count", "fk_ten"], "allow list minus skip list: %s" % logged)
    check(records[0]["args"]["filter"] == "fk_six,fk_ten,fk_count" and records[0]["args"]["skip"] == "fk_six", "loaded line")
    counts = counts_of(records)
    check(counts.get("fk_six") == 3 and counts.get("fk_cf") == 1, "skipped functions are still counted: %s" % counts)


def check_unlimited(records):
    fns = by_fn(records)
    check(len(fns["fk_count"]) == 25 and len(fns["fk_thr"]) == 200 and "_trace_capped" not in fns, "MAX_CALLS=0")


def check_sudden(records):
    counts = [r for r in records if r["fn"] == "_trace_counts"]
    check(len(counts) == 1, "sudden: one periodic _trace_counts record (no atexit after _exit), got %d" % len(counts))
    if counts:
        c = counts[0]["args"]["counts"]
        check(c.get("fk_six") == 3 and c.get("fk_count") == 25 and c.get("fk_deep") == 2,
              "sudden: cumulative counts, including the call that triggered it: %s" % c)
        first = records[0]["ns"]
        check(counts[0]["ns"] - first >= 2_000_000_000, "sudden: written at least 2 s after load")


def main():
    ap = argparse.ArgumentParser()
    for name in ("full", "cap", "filter", "unlimited", "sudden"):
        ap.add_argument("--" + name, required=True)
    args = ap.parse_args()
    check_full(load(args.full))
    check_cap(load(args.cap))
    check_filter(load(args.filter))
    check_unlimited(load(args.unlimited))
    check_sudden(load(args.sudden))
    if failures:
        print("%d check(s) failed" % len(failures), file=sys.stderr)
        return 1
    print("check_trace: all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
