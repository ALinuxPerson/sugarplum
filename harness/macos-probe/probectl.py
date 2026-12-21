#!/usr/bin/python3
"""probectl: thin command-line client for SugarplumProbe's JSON socket (runs inside the guest).

Every sub-command maps to one request and prints the JSON reply (exit status 1 when ok is false).

  probectl.py ping
  probectl.py apps [--all] [--detail] | state [--clear] | dock-items | close-windows (--pid N | --bundle-id ID) | input-reset | input-source [--id ID] | activate-app (--pid N | --bundle-id ID)
  probectl.py windows [--all] [--detail]
  probectl.py capture WID PATH [--options N]
  probectl.py post move X Y | down X Y | up X Y | click X Y [--count N] [--button left|right|other]
                    | drag X1 Y1 X2 Y2 [--steps N] [--duration S] | key KEYCODE [--flags cmd,shift]
                    | scroll DY [--dx N] [--x X --y Y]
  probectl.py tap-start PATH | tap-stop
  probectl.py menubar | spaces
  probectl.py test activate|window|panel|tooltip|status_item|close_key|menubar_titles|sheet|modal|popup_menu|close
                    [--x X --y Y --w W --h H --title T --settle S --activate|--no-activate]
                    panel: [--floating|--no-floating] [--nonactivating] [--becomes-key-only-if-needed] [--hides-on-deactivate]
                    status_item: [--menu]   popup_menu: [--menu-seconds S]   modal: [--modal-seconds S]
  probectl.py raw-window [--x X --y Y --w W --h H --level L --color R,G,B --no-flush --order none|front|above|below --rel WID] | raw-close
  probectl.py sls-order WID MODE REL | sls-order-list --wids 1,2 --ops 1,1 --rels 0,0
  probectl.py sls-order-front-conditionally WID T     (T: ns number, zero, now, last_event, stale, future)
  probectl.py sls-transaction --ops '[{"op":"order","wid":N,"mode":1,"rel":0},{"op":"level","wid":N,"level":3}]' [--sync] [--gap-ms MS]
  probectl.py trace [--path DYLIB] | quit
  probectl.py raw '{"cmd": "ping"}'

The socket is /tmp/sugarplum-probe.sock unless SUGARPLUM_HARNESS_PROBE_SOCKET is set.
"""
import argparse
import json
import os
import socket
import sys


def request(req, timeout):
    path = os.environ.get("SUGARPLUM_HARNESS_PROBE_SOCKET", "/tmp/sugarplum-probe.sock")
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(timeout)
    try:
        s.connect(path)
    except OSError as e:
        return {"ok": False, "error": "cannot connect to %s: %s (is SugarplumProbe running?)" % (path, e)}
    req = dict(req)
    req.setdefault("timeout", max(1, timeout - 2))
    s.sendall((json.dumps(req) + "\n").encode())
    buf = b""
    try:
        while b"\n" not in buf:
            chunk = s.recv(65536)
            if not chunk:
                break
            buf += chunk
    except socket.timeout:
        return {"ok": False, "error": "client timeout"}
    finally:
        s.close()
    try:
        return json.loads(buf.decode())
    except ValueError:
        return {"ok": False, "error": "bad reply: %r" % buf[:200]}


def build_parser():
    p = argparse.ArgumentParser(prog="probectl.py", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--timeout", type=float, default=40.0, help="client timeout in seconds")
    sub = p.add_subparsers(dest="cmd", required=True)
    sub.add_parser("ping")
    ap = sub.add_parser("apps")
    ap.add_argument("--all", action="store_true")
    ap.add_argument("--detail", action="store_true", help="add psn, key_window, main_window per app and frontmost_pid, menubar_owner_pid")
    st = sub.add_parser("state", help="the probe's own windows, key/main state, mouse-down and activation logs")
    st.add_argument("--clear", action="store_true", help="reset the logs after reading")
    sub.add_parser("dock-items", help="the Dock's items through AX")
    cw = sub.add_parser("close-windows", help="press the close button of every AX window of an app")
    cw.add_argument("--pid", type=int)
    cw.add_argument("--bundle-id")
    sub.add_parser("input-reset", help="release modifiers and buttons, Caps Lock off, US layout")
    isr = sub.add_parser("input-source", help="select a keyboard input source and print the previous one (without --id: only report the current one)")
    isr.add_argument("--id", help="e.g. com.apple.keylayout.German")
    aa = sub.add_parser("activate-app")
    aa.add_argument("--pid", type=int)
    aa.add_argument("--bundle-id")
    w = sub.add_parser("windows")
    w.add_argument("--all", action="store_true", help="include off-screen windows")
    w.add_argument("--detail", action="store_true", help="add SkyLight level, tags and ordered_in per window")
    c = sub.add_parser("capture")
    c.add_argument("wid", type=int)
    c.add_argument("path")
    c.add_argument("--options", type=lambda v: int(v, 0))
    c.add_argument("--no-fallback", action="store_true")

    post = sub.add_parser("post")
    post.add_argument("action", choices=["move", "down", "up", "click", "drag", "key", "scroll"])
    post.add_argument("args", nargs="*", type=float, help="coordinates / keycode / dy, depending on the action")
    post.add_argument("--button", default="left", choices=["left", "right", "other"])
    post.add_argument("--count", type=int)
    post.add_argument("--steps", type=int)
    post.add_argument("--duration", type=float)
    post.add_argument("--flags", help="cmd,shift,alt,ctrl,fn,caps or a number")
    post.add_argument("--hold", type=float)
    post.add_argument("--dx", type=float)
    post.add_argument("--units", choices=["pixel", "line"])
    post.add_argument("--x", type=float)
    post.add_argument("--y", type=float)
    post.add_argument("--down-only", action="store_true")
    post.add_argument("--up-only", action="store_true")

    ts = sub.add_parser("tap-start")
    ts.add_argument("path")
    ts.add_argument("--where", choices=["session", "hid"])
    sub.add_parser("tap-stop")
    sub.add_parser("menubar")
    sub.add_parser("spaces")
    t = sub.add_parser("test")
    t.add_argument("scenario", choices=["activate", "window", "panel", "tooltip", "status_item", "close_key", "menubar_titles", "sheet",
                                           "modal", "popup_menu", "close"])
    for k in ("x", "y", "w", "h", "settle", "modal_seconds", "menu_seconds"):
        t.add_argument("--" + k.replace("_", "-"), type=float, dest=k)
    t.add_argument("--title")
    for k, d in (("activate", "activate the probe (default depends on the scenario)"),
                 ("floating", "panel: floatingPanel (default on)")):
        t.add_argument("--" + k, dest=k, action="store_true", default=None, help=d)
        t.add_argument("--no-" + k, dest=k, action="store_false", help="turn " + k + " off")
    for k in ("nonactivating", "becomes_key_only_if_needed", "hides_on_deactivate", "menu"):
        t.add_argument("--" + k.replace("_", "-"), dest=k, action="store_true", default=None)
    t.add_argument("--titles", help="comma-separated menu titles for menubar_titles")
    rw = sub.add_parser("raw-window", help="SLSNewWindow window with a solid fill (audit O-1 to O-5)")
    for k in ("x", "y", "w", "h", "level"):
        rw.add_argument("--" + k, type=float, dest=k)
    rw.add_argument("--color", help="r,g,b in 0..1 (default: distinct per window)")
    rw.add_argument("--no-flush", action="store_true", help="skip SLSFlushWindow (the fill is still flushed through its context)")
    rw.add_argument("--order", choices=["none", "front", "above", "below"])
    rw.add_argument("--rel", type=int, help="relative window id for the order (default 0)")
    sub.add_parser("raw-close", help="SLSReleaseWindow for every raw window")
    so = sub.add_parser("sls-order", help="SLSOrderWindow")
    for k in ("wid", "mode", "rel"):
        so.add_argument(k, type=int)
    sl = sub.add_parser("sls-order-list", help="SLSOrderWindowList with three parallel arrays")
    for k in ("wids", "ops", "rels"):
        sl.add_argument("--" + k, required=True, help="comma-separated integers")
    sf = sub.add_parser("sls-order-front-conditionally", help="SLSOrderFrontConditionally")
    sf.add_argument("wid", type=int)
    sf.add_argument("t", help="ns number, zero, now, last_event, stale or future")
    stx = sub.add_parser("sls-transaction", help="SLSTransactionCreate, ops, commit, with window stacks between the steps")
    stx.add_argument("--ops", required=True, help="JSON list of {op:order,wid,mode,rel} or {op:level,wid,level}")
    stx.add_argument("--sync", action="store_true")
    stx.add_argument("--gap-ms", type=float, dest="gap_ms")
    tr = sub.add_parser("trace")
    tr.add_argument("--path")
    sub.add_parser("quit")
    r = sub.add_parser("raw")
    r.add_argument("json")
    return p


def build_request(a):
    if a.cmd == "raw":
        return json.loads(a.json)
    if a.cmd == "ping" or a.cmd == "menubar" or a.cmd == "spaces" or a.cmd == "quit":
        return {"cmd": a.cmd}
    if a.cmd == "apps":
        return {"cmd": "apps", "all": a.all, "detail": a.detail}
    if a.cmd == "state":
        return {"cmd": "state", "clear": a.clear}
    if a.cmd == "close-windows":
        r = {"cmd": "close_windows"}
        if a.pid is not None:
            r["pid"] = a.pid
        if a.bundle_id:
            r["bundle_id"] = a.bundle_id
        return r
    if a.cmd == "input-reset":
        return {"cmd": "input_reset"}
    if a.cmd == "input-source":
        r = {"cmd": "input_source"}
        if a.id:
            r["id"] = a.id
        return r
    if a.cmd == "dock-items":
        return {"cmd": "dock_items"}
    if a.cmd == "activate-app":
        r = {"cmd": "activate_app"}
        if a.pid is not None:
            r["pid"] = a.pid
        if a.bundle_id:
            r["bundle_id"] = a.bundle_id
        return r
    if a.cmd == "windows":
        return {"cmd": "windows", "all": a.all, "detail": a.detail}
    if a.cmd == "capture":
        r = {"cmd": "capture", "wid": a.wid, "path": os.path.abspath(a.path)}
        if a.options is not None:
            r["options"] = a.options
        if a.no_fallback:
            r["no_fallback"] = True
        return r
    if a.cmd == "raw-window":
        r = {"cmd": "raw_window"}
        for k in ("x", "y", "w", "h", "level", "color", "order", "rel"):
            if getattr(a, k) is not None:
                r[k] = getattr(a, k)
        if a.no_flush:
            r["flush"] = False
        return r
    if a.cmd == "raw-close":
        return {"cmd": "raw_close"}
    if a.cmd == "sls-order":
        return {"cmd": "sls_order", "wid": a.wid, "mode": a.mode, "rel": a.rel}
    if a.cmd == "sls-order-list":
        return {"cmd": "sls_order_list", **{k: [int(v) for v in getattr(a, k).split(",")] for k in ("wids", "ops", "rels")}}
    if a.cmd == "sls-order-front-conditionally":
        t = a.t
        try:
            t = int(t, 0)
        except ValueError:
            pass
        return {"cmd": "sls_order_front_conditionally", "wid": a.wid, "t": t}
    if a.cmd == "sls-transaction":
        r = {"cmd": "sls_transaction", "ops": json.loads(a.ops), "sync": a.sync}
        if a.gap_ms is not None:
            r["gap_ms"] = a.gap_ms
        return r
    if a.cmd == "tap-start":
        r = {"cmd": "tap_start", "path": os.path.abspath(a.path)}
        if a.where:
            r["where"] = a.where
        return r
    if a.cmd == "tap-stop":
        return {"cmd": "tap_stop"}
    if a.cmd == "trace":
        return {"cmd": "trace", **({"path": a.path} if a.path else {})}
    if a.cmd == "test":
        r = {"cmd": "test", "scenario": a.scenario}
        for k in ("x", "y", "w", "h", "settle", "modal_seconds", "menu_seconds", "title"):
            if getattr(a, k) is not None:
                r[k] = getattr(a, k)
        for k in ("activate", "floating", "nonactivating", "becomes_key_only_if_needed", "hides_on_deactivate", "menu"):
            if getattr(a, k) is not None:
                r[k] = getattr(a, k)
        if a.titles:
            r["titles"] = a.titles.split(",")
        return r
    # post
    r = {"cmd": "post", "action": a.action, "button": a.button}
    n = a.args
    names = {
        "move": ["x", "y"], "down": ["x", "y"], "up": ["x", "y"], "click": ["x", "y"],
        "drag": ["x1", "y1", "x2", "y2"], "key": ["keycode"], "scroll": ["dy"],
    }[a.action]
    if len(n) != len(names):
        sys.exit("post %s needs %d numbers: %s" % (a.action, len(names), " ".join(names)))
    for k, v in zip(names, n):
        r[k] = int(v) if k == "keycode" else v
    for k in ("count", "steps", "duration", "flags", "hold", "dx", "units", "x", "y"):
        v = getattr(a, k, None)
        if v is not None and not (k in ("x", "y") and a.action != "scroll"):
            r[k] = v
    if a.down_only:
        r["down_only"] = True
    if a.up_only:
        r["up_only"] = True
    if isinstance(r.get("flags"), str) and r["flags"].isdigit():
        r["flags"] = int(r["flags"])
    return r


def main():
    a = build_parser().parse_args()
    reply = request(build_request(a), a.timeout)
    print(json.dumps(reply, indent=2, sort_keys=True))
    return 0 if reply.get("ok") else 1


if __name__ == "__main__":
    sys.exit(main())
