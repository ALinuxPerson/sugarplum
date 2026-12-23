#!/usr/bin/env python3
"""The greppable verdict lines of `just vm-test calculator-apple-skylight` and `paired-mixed`, from the compositor's log and the window lists.

Usage:
  sugarplum-vm-apple-skylight.py window WSLOG LOGDIR
  sugarplum-vm-apple-skylight.py events WSLOG LOGDIR
  sugarplum-vm-apple-skylight.py backing WSLOG LOGDIR
  sugarplum-vm-apple-skylight.py menu WSLOG LOGDIR --label LABEL
  sugarplum-vm-apple-skylight.py result WSLOG LOGDIR [--expect-unhandled NAME]... [--startup-failed] [--require-menus]

WSLOG is the compositor's log of this run (`windowserver.log`, started with `sugarplum_windowserver=debug` so that it has the
`texture upload` lines); LOGDIR holds the window lists the runner saved (`aw-<label>.json`, OP_WINDOW_LIST). Stdlib only.

window   prints one line:
           APPLE_SKYLIGHT_WINDOW visible=yes|no drawn=yes|no frames=N wid=W size=WxH ordered_in=yes|no onscreen=yes|no
         for the Calculator connection's largest window. `visible` is "on screen with a size", as before. `drawn=yes` needs
         both: the server accepted at least one frame for that pid and window in this run (`frames` counts its
         `window flushed pid=P wid=W` lines) and the compositor imported it (a `texture upload pid=P wid=W` line).
events   prints one informational line, which no verdict reads:
           APPLE_SKYLIGHT_EVENTS wakes=N fetches=N records=N
         for the Calculator connection's pid: the wakeups the server queued for it (`mach event wake pid=P` debug lines of
         `sugarplum_windowserver_mach`, which the runner's `sugarplum_windowserver=debug` filter lets through, as a filter
         matches every target it is a prefix of), its
         `GetPortStreamOutofline` calls (`mach event stream pid=P ...` lines, empty ones too) and the records they carried
         (the `records=` of those lines). All 0 when there is no connection. After a run that clicked, `records` is the
         events and notifications Calculator was sent.
backing  prints one informational line, which no verdict reads:
           APPLE_SKYLIGHT_BACKING windows=N frames=N opaque=yes|no
         for the frames the server published from the Calculator process's Mach window backings (the `mach backing frame
         pid=P wid=W ... opaque_pixels=N` debug lines): how many windows had one, how many there were, and whether any
         had a pixel that is not fully transparent. `windows=0 frames=0 opaque=no` when there is none.
menu     prints one line, for a menu step the runner has just done:
           APPLE_SKYLIGHT_MENU label=LABEL onscreen=yes|no|unknown wid=W size=WxH
         for `aw-LABEL.json`: whether a window of the Calculator connection's pid at level 101, an open menu, is on screen,
         and the front one's id and size (0 and 0x0 without one). `unknown` when there is no such list or no connection.
         `result --require-menus` checks the same thing for every label of MENU_STEPS.
result   prints the last line of the run:
           APPLE_SKYLIGHT_RESULT ok reasons=none
           APPLE_SKYLIGHT_RESULT degraded reasons=startup,no-connection,not-visible,not-drawn,menu:LABEL,unhandled:A+B
         `ok` only if the Calculator connection was made, its window is visible and drawn, and every `unhandled routine=`
         the server logged is one of the --expect-unhandled names (the runner's list of routines known to be missing).
         --startup-failed says that the runner did not see the window it waits for, so no input step ran (`startup`).
         --require-menus says that the menu steps ran: each label whose `menu` line does not have the state MENU_STEPS
         wants, `unknown` included, is a `menu:LABEL` of its own.
The window list used is the latest one that has a window of the app's pid (else the latest), picked by file time.
"""
import argparse
import json
import re
import sys
from pathlib import Path

CONNECTION = re.compile(r"Mach connection\b.*\bbundle=com\.apple\.calculator\b")
MENU_LEVEL = 101  # kCGPopUpMenuWindowLevel
# The runner's menu steps, in order, and whether a menu is on screen after each.
MENU_STEPS = {"menu-open": "yes", "menu-chosen": "no", "menu-reopened": "yes", "menu-basic": "no"}
UNHANDLED = re.compile(r"\bunhandled routine=([A-Za-z0-9_]+)")


def token(line, name):
    """The value of a `name=value` field of a log line, as a whole word."""
    match = re.search(r"(?:^|\s)%s=(\S+)" % re.escape(name), line)
    return match.group(1) if match else None


def app_pid(lines):
    """The pid of the first Calculator Mach connection the server logged, or None."""
    for line in lines:
        if CONNECTION.search(line):
            pid = token(line, "pid")
            if pid is not None and pid.isdigit():
                return int(pid)
    return None


def listings(logdir):
    """The saved window lists, newest first."""
    found = []
    for path in sorted(Path(logdir).glob("aw-*.json")):
        try:
            found.append((path.stat().st_mtime, path.name, json.loads(path.read_text())))
        except (OSError, ValueError):
            continue
    found.sort(key=lambda item: (item[0], item[1]), reverse=True)
    return [item[2] for item in found]


def largest_window(pid, lists):
    """The pid's largest window, visible or not, from the newest list that has one."""
    for listing in lists:
        mine = [w for w in listing.get("windows", []) if w.get("owner_pid") == pid]
        if mine:
            return max(mine, key=lambda w: w["bounds"]["w"] * w["bounds"]["h"])
    return None


def count(lines, message, pid, wid):
    pattern = re.compile(r"%s pid=%d wid=%d(?:\s|$)" % (re.escape(message), pid, wid))
    return sum(1 for line in lines if pattern.search(line))


def observe(lines, lists):
    pid = app_pid(lines)
    window = largest_window(pid, lists) if pid is not None else None
    if window is None:
        return {"pid": pid, "visible": False, "drawn": False, "frames": 0, "wid": 0, "size": "0x0",
                "ordered_in": False, "onscreen": False}
    bounds = window["bounds"]
    wid = window["number"]
    frames = count(lines, "window flushed", pid, wid)
    uploaded = count(lines, "texture upload", pid, wid) > 0
    return {
        "pid": pid,
        "visible": bool(window["onscreen"]) and bounds["w"] * bounds["h"] > 0,
        "drawn": frames >= 1 and uploaded,
        "frames": frames,
        "wid": wid,
        "size": "%dx%d" % (bounds["w"], bounds["h"]),
        "ordered_in": bool(window["ordered_in"]),
        "onscreen": bool(window["onscreen"]),
    }


def events_line(lines, pid):
    wakes = fetches = records = 0
    if pid is not None:
        wake = re.compile(r"mach event wake pid=%d(?:\s|$)" % pid)
        fetch = re.compile(r"mach event stream pid=%d\s.*?\brecords=(\d+)" % pid)
        for line in lines:
            if wake.search(line):
                wakes += 1
            else:
                match = fetch.search(line)
                if match:
                    fetches += 1
                    records += int(match.group(1))
    return "APPLE_SKYLIGHT_EVENTS wakes=%d fetches=%d records=%d" % (wakes, fetches, records)


def yes(value):
    return "yes" if value else "no"


def backing_line(lines, pid):
    windows, frames, opaque = set(), 0, False
    if pid is not None:
        frame = re.compile(r"mach backing frame pid=%d wid=(\d+)\s.*?\bopaque_pixels=(\d+)" % pid)
        for line in lines:
            match = frame.search(line)
            if match:
                windows.add(int(match.group(1)))
                frames += 1
                opaque = opaque or int(match.group(2)) > 0
    return "APPLE_SKYLIGHT_BACKING windows=%d frames=%d opaque=%s" % (len(windows), frames, yes(opaque))


def open_menu(pid, logdir, label):
    """Whether a menu of the pid's is on screen in the list saved under the label (yes, no or unknown), its id and size."""
    onscreen, wid, size = "unknown", 0, "0x0"
    try:
        windows = json.loads((Path(logdir) / ("aw-%s.json" % label)).read_text()).get("windows", [])
    except (OSError, ValueError):
        windows = None
    if pid is not None and windows is not None:
        # The list is front to back.
        menu = next((w for w in windows
                     if w.get("owner_pid") == pid and w.get("level") == MENU_LEVEL and w.get("onscreen")), None)
        onscreen = yes(menu)
        if menu:
            wid, size = menu["number"], "%dx%d" % (menu["bounds"]["w"], menu["bounds"]["h"])
    return onscreen, wid, size


def menu_line(pid, logdir, label):
    return "APPLE_SKYLIGHT_MENU label=%s onscreen=%s wid=%d size=%s" % (label, *open_menu(pid, logdir, label))


def window_line(seen):
    return "APPLE_SKYLIGHT_WINDOW visible=%s drawn=%s frames=%d wid=%d size=%s ordered_in=%s onscreen=%s" % (
        yes(seen["visible"]), yes(seen["drawn"]), seen["frames"], seen["wid"], seen["size"],
        yes(seen["ordered_in"]), yes(seen["onscreen"]))


def result_line(lines, seen, expected, startup_failed, menus):
    """The verdict. `menus` has the on-screen state of each menu step's label, and is empty if none is required."""
    reasons = []
    if startup_failed:
        reasons.append("startup")
    if seen["pid"] is None:
        reasons.append("no-connection")
    if not seen["visible"]:
        reasons.append("not-visible")
    if not seen["drawn"]:
        reasons.append("not-drawn")
    reasons += ["menu:" + label for label, onscreen in menus.items() if onscreen != MENU_STEPS[label]]
    unexpected = sorted({m.group(1) for line in lines for m in [UNHANDLED.search(line)] if m} - set(expected))
    if unexpected:
        reasons.append("unhandled:" + "+".join(unexpected))
    return "APPLE_SKYLIGHT_RESULT %s reasons=%s" % ("degraded" if reasons else "ok", ",".join(reasons) or "none")


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("what", choices=["window", "events", "backing", "menu", "result"])
    ap.add_argument("wslog", type=Path)
    ap.add_argument("logdir", type=Path)
    ap.add_argument("--label", default="menu-open")
    ap.add_argument("--expect-unhandled", action="append", default=[], metavar="NAME")
    ap.add_argument("--startup-failed", action="store_true")
    ap.add_argument("--require-menus", action="store_true")
    args = ap.parse_args(argv)
    try:
        lines = args.wslog.read_text(errors="replace").splitlines()
    except OSError:
        lines = []
    seen = observe(lines, listings(args.logdir))
    if args.what == "window":
        print(window_line(seen))
    elif args.what == "events":
        print(events_line(lines, seen["pid"]))
    elif args.what == "backing":
        print(backing_line(lines, seen["pid"]))
    elif args.what == "menu":
        print(menu_line(seen["pid"], args.logdir, args.label))
    else:
        steps = MENU_STEPS if args.require_menus else {}
        menus = {label: open_menu(seen["pid"], args.logdir, label)[0] for label in steps}
        print(result_line(lines, seen, args.expect_unhandled, args.startup_failed, menus))
    return 0


if __name__ == "__main__":
    sys.exit(main())
