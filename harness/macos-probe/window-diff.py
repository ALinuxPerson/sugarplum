#!/usr/bin/env python3
"""window-diff: compare two window lists (stdlib only).

  window-diff.py A.json B.json [--onscreen] [--label-a NAME] [--label-b NAME] [--json]
  window-diff.py --self-test

Each input is either the probe's `windows --all --detail` reply (Big Sur: bounds {X,Y,Width,Height},
`name`, `owner_name`, `layer`, `level`, `ordered_in`, `onscreen`, `index`, `z`) or the file our WindowServer
writes for its `window-list` (bounds {x,y,w,h}, `title`, `level`, `ordered_in`, `onscreen`, `tier`). The probe's
list has the on-screen windows first, front to back, each with `z` (0 = front), then the off-screen ones with
`z` null (their order means nothing); ours lists every window front to back. Window numbers differ between
systems, so windows are matched by title and size (then size and level) and named by their stacking ordinal
(the probe's `z`; the file position for ours; 0 is the front); the output lists, per matched window,
differences in level, ordered_in, onscreen and bounds, then on-screen pairs whose relative order differs
(off-screen windows are ignored there), then windows only one side has. --onscreen drops windows that are
not on screen first.
"""
import argparse
import json
import sys


def load(path):
    with open(path) as f:
        data = json.load(f)
    return data["windows"] if isinstance(data, dict) else data


def normalize(raw, onscreen_only):
    """Windows in the file's order (front to back) as dicts with common keys."""
    out = []
    for i, w in enumerate(raw):
        b = w.get("bounds") or {}
        if "Width" in b:
            bounds = (b.get("X", 0), b.get("Y", 0), b.get("Width", 0), b.get("Height", 0))
        else:
            bounds = (b.get("x", 0), b.get("y", 0), b.get("w", 0), b.get("h", 0))
        level = w.get("level")
        if level is None:
            level = w.get("layer")
        out.append({
            "file_index": i,
            "number": w.get("number"),
            "owner": w.get("owner_name") or w.get("owner_pid"),
            "title": w.get("title") if w.get("title") is not None else (w.get("name") or ""),
            "level": level,
            "ordered_in": w.get("ordered_in"),
            "onscreen": bool(w.get("onscreen")),
            "bounds": tuple(round(float(v)) for v in bounds),
        })
    if onscreen_only:
        out = [w for w in out if w["onscreen"]]
    if any("z" in w for w in raw):
        # The probe: ordinal = z for on-screen windows; off-screen ones (z null) follow, after the last z.
        zs = {w["file_index"]: raw[w["file_index"]].get("z") for w in out}
        top = max([z for z in zs.values() if z is not None], default=-1) + 1
        for w in out:
            z = zs[w["file_index"]]
            w["ordinal"] = z if z is not None else top
            if z is None:
                top += 1
    else:
        for ordinal, w in enumerate(out):
            w["ordinal"] = ordinal
    return out


def size(w):
    return w["bounds"][2:]


def match(a, b):
    """Pairs (wa, wb) matched by title+size, then size+level, nearest ordinal first."""
    used = set()
    pairs = []
    for rule in ("title", "level"):
        for wa in a:
            if wa["ordinal"] in {p[0]["ordinal"] for p in pairs}:
                continue
            best = None
            for wb in b:
                if wb["ordinal"] in used or size(wa) != size(wb):
                    continue
                if rule == "title" and not (wa["title"] and wa["title"] == wb["title"]):
                    continue
                if rule == "level" and wa["level"] != wb["level"]:
                    continue
                key = abs(wa["ordinal"] - wb["ordinal"])
                if best is None or key < best[0]:
                    best = (key, wb)
            if best:
                used.add(best[1]["ordinal"])
                pairs.append((wa, best[1]))
    pairs.sort(key=lambda p: p[0]["ordinal"])
    return pairs


def label(w):
    return "#%d %s%s %dx%d" % (w["ordinal"], w["owner"] if w["owner"] is not None else "?",
                                " %r" % w["title"] if w["title"] else "", w["bounds"][2], w["bounds"][3])


def diff(a, b):
    pairs = match(a, b)
    matched_a = {p[0]["ordinal"] for p in pairs}
    matched_b = {p[1]["ordinal"] for p in pairs}
    result = {"matched": [], "order": [], "only_a": [], "only_b": []}
    for wa, wb in pairs:
        d = {}
        for key in ("level", "ordered_in", "onscreen", "bounds"):
            if wa[key] != wb[key] and wa[key] is not None and wb[key] is not None:
                d[key] = [wa[key], wb[key]]
        result["matched"].append({"a": label(wa), "b": label(wb), "ordinal_a": wa["ordinal"], "ordinal_b": wb["ordinal"], "differences": d})
    for i, (a1, b1) in enumerate(pairs):
        for a2, b2 in pairs[i + 1:]:
            # a1 is in front of a2 (smaller ordinal); the same must hold in B. Off-screen windows have no order.
            if not (a1["onscreen"] and a2["onscreen"] and b1["onscreen"] and b2["onscreen"]):
                continue
            if b1["ordinal"] > b2["ordinal"]:
                result["order"].append("%s is in front of %s in A, behind it in B" % (label(a1), label(a2)))
    result["only_a"] = [label(w) for w in a if w["ordinal"] not in matched_a]
    result["only_b"] = [label(w) for w in b if w["ordinal"] not in matched_b]
    return result


def report(result, la, lb):
    differing = [m for m in result["matched"] if m["differences"]]
    print("matched %d windows, %d differ, %d order inversions, %d only in %s, %d only in %s" % (
        len(result["matched"]), len(differing), len(result["order"]), len(result["only_a"]), la, len(result["only_b"]), lb))
    for m in differing:
        print("  %s (%s) / %s (%s)" % (m["a"], la, m["b"], lb))
        for key, (va, vb) in sorted(m["differences"].items()):
            print("    %s: %s=%s %s=%s" % (key, la, va, lb, vb))
    for line in result["order"]:
        print("  order: " + line)
    for line in result["only_a"]:
        print("  only %s: %s" % (la, line))
    for line in result["only_b"]:
        print("  only %s: %s" % (lb, line))


def self_test():
    probe = [
        {"number": 90, "z": 0, "owner_name": "SugarplumProbe", "layer": 101, "level": 101, "ordered_in": True, "onscreen": True,
         "name": "", "bounds": {"X": 5, "Y": 5, "Width": 100, "Height": 200}},
        {"number": 80, "z": 1, "owner_name": "TextEdit", "layer": 0, "level": 0, "ordered_in": True, "onscreen": True,
         "name": "Untitled", "bounds": {"X": 100, "Y": 50, "Width": 500, "Height": 400}},
        {"number": 70, "z": 2, "owner_name": "Calculator", "layer": 0, "level": 0, "ordered_in": True, "onscreen": True,
         "name": "Calculator", "bounds": {"X": 700, "Y": 50, "Width": 232, "Height": 321}},
        {"number": 60, "z": 3, "owner_name": "Dock", "layer": 20, "level": 20, "ordered_in": True, "onscreen": True,
         "name": "", "bounds": {"X": 0, "Y": 0, "Width": 1280, "Height": 800}},
    ]
    ours = {"count": 4, "windows": [
        {"number": 107, "owner_pid": 9, "level": 101, "tier": "above_dock", "ordered_in": True, "onscreen": True,
         "title": "", "bounds": {"x": 5, "y": 5, "w": 100, "h": 200}},
        {"number": 105, "owner_pid": 8, "level": 0, "tier": "below_dock", "ordered_in": True, "onscreen": True,
         "title": "Calculator", "bounds": {"x": 700, "y": 50, "w": 232, "h": 321}},
        {"number": 104, "owner_pid": 7, "level": 0, "tier": "below_dock", "ordered_in": False, "onscreen": False,
         "title": "Untitled", "bounds": {"x": 100, "y": 50, "w": 500, "h": 410}},
        {"number": 103, "owner_pid": 6, "level": 20, "tier": "dock", "ordered_in": True, "onscreen": True,
         "title": "", "bounds": {"x": 0, "y": 0, "w": 1280, "h": 800}},
    ]}
    a = normalize(probe, False)
    b = normalize(ours["windows"], False)
    result = diff(a, b)
    ok = True

    def check(cond, text):
        nonlocal ok
        if not cond:
            ok = False
            print("self-test FAIL: " + text, file=sys.stderr)
    # TextEdit is 410 high in B, so it only matches by neither rule: unmatched on both sides.
    check(len(result["matched"]) == 3, "three windows match (got %d)" % len(result["matched"]))
    check(not any(m["differences"] for m in result["matched"]), "matched windows have no differences")
    check(len(result["only_a"]) == 1 and "TextEdit" in result["only_a"][0], "TextEdit only in A: %s" % result["only_a"])
    check(len(result["only_b"]) == 1 and "Untitled" in result["only_b"][0], "Untitled only in B: %s" % result["only_b"])
    # Same size now: differences in onscreen/ordered_in, and Calculator swapped with TextEdit.
    ours["windows"][2]["bounds"]["h"] = 400
    result = diff(a, normalize(ours["windows"], False))
    te = [m for m in result["matched"] if "Untitled" in m["b"]][0]
    check(set(te["differences"]) == {"ordered_in", "onscreen"}, "TextEdit differs in ordered_in and onscreen: %s" % te["differences"])
    check(result["order"] == [], "no order inversion while TextEdit is off screen in B: %s" % result["order"])
    ours["windows"][2]["onscreen"] = True
    result = diff(a, normalize(ours["windows"], False))
    check(len(result["order"]) == 1 and "TextEdit" in result["order"][0], "one order inversion: %s" % result["order"])
    # The probe lists off-screen windows last with z null, whatever their file position: they get no inversion.
    shuffled = [dict(probe[0]), dict(probe[3], z=None, onscreen=False), dict(probe[1]), dict(probe[2])]
    shuffled[2]["z"], shuffled[3]["z"] = 1, 2
    n = normalize(shuffled, False)
    check([w["ordinal"] for w in n] == [0, 3, 1, 2], "z gives the ordinals, null z goes last: %s" % [w["ordinal"] for w in n])
    report(result, "bigsur", "ours")
    ours["windows"][2]["onscreen"] = False
    check(len(normalize(ours["windows"], True)) == 3, "--onscreen drops the off-screen window")
    print("self-test " + ("ok" if ok else "FAILED"))
    return 0 if ok else 1


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("a", nargs="?")
    p.add_argument("b", nargs="?")
    p.add_argument("--onscreen", action="store_true")
    p.add_argument("--label-a", default="A")
    p.add_argument("--label-b", default="B")
    p.add_argument("--json", action="store_true")
    p.add_argument("--self-test", action="store_true")
    args = p.parse_args()
    if args.self_test:
        return self_test()
    if not args.a or not args.b:
        p.error("two files are required")
    result = diff(normalize(load(args.a), args.onscreen), normalize(load(args.b), args.onscreen))
    if args.json:
        print(json.dumps(result, indent=2))
    else:
        report(result, args.label_a, args.label_b)
    return 0


if __name__ == "__main__":
    sys.exit(main())
