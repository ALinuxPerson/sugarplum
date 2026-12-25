#!/usr/bin/env python3
"""The greppable verdict lines of sugarplum-vm-native-events.sh, sugarplum-vm-finder.sh, sugarplum-vm-dock.sh and
sugarplum-vm-sddm-session.sh, from the compositor's log and the window lists.

Usage:
  sugarplum-vm-apple-skylight.py window WSLOG LOGDIR [--app APP]
  sugarplum-vm-apple-skylight.py events WSLOG LOGDIR [--app APP]
  sugarplum-vm-apple-skylight.py backing WSLOG LOGDIR [--app APP]
  sugarplum-vm-apple-skylight.py pid WSLOG LOGDIR [--app APP]
  sugarplum-vm-apple-skylight.py layout WSLOG LOGDIR [--app APP] [--expect-letters LETTERS]
  sugarplum-vm-apple-skylight.py menu WSLOG LOGDIR --label LABEL [--app APP]
  sugarplum-vm-apple-skylight.py result WSLOG LOGDIR [--app APP]... [--expect-unhandled NAME]... [--startup-failed]
                                                     [--require-menus] [--require-browser] [--expect-letters LETTERS]

WSLOG is the compositor's log of this run (`windowserver.log`, started with `sugarplum_windowserver=debug` so that it has the
`texture upload` lines); LOGDIR holds the window lists the runner saved (`aw-<label>.json`, OP_WINDOW_LIST). Stdlib only.

APP is `calculator` (the default), `textedit`, `finder`, `dock`, `systemuiserver` or `controlcenter`, with `@LABEL` to judge its
window by the list saved under that label alone, for an app whose window is closed before the run ends. Without it the list
used is the latest one that has a window of the app's pid (else the latest), picked by file time. An app is found by the
bundle id of its first Mach connection.

window   prints one line:
           APPLE_SKYLIGHT_WINDOW app=APP visible=yes|no drawn=yes|no frames=N wid=W size=WxH ordered_in=yes|no onscreen=yes|no
         for the app's largest window. `visible` is "on screen with a size". `drawn=yes` needs both: the server accepted at
         least one frame for that pid and window in this run (`frames` counts its `window flushed pid=P wid=W` lines) and the
         compositor imported it (a `texture upload pid=P wid=W` line).
         For finder it prints two lines, with `role=largest` or `role=browser` after the app, and the level and title of the
         window at the end. The largest window is the desktop (1280x800, far below level 0) once Finder has made it. The
         browser is its largest titled window at level 0 that is not the Go to Folder sheet, from the newest list that has one.
         For dock the window is one at Dock's own level 20, not the desktop picture. Several of those are as large as the
         display, and most stay blank, so it is the one with the most frames.
         For systemuiserver and controlcenter it is the largest status item, a window at level 25.
events   prints one informational line, which no verdict reads:
           APPLE_SKYLIGHT_EVENTS app=APP wakes=N fetches=N records=N
         for the app's pid: the wakeups the server queued for it (`mach event wake pid=P` debug lines of
         `sugarplum_windowserver_mach`, which the runner's `sugarplum_windowserver=debug` filter lets through, as a filter
         matches every target it is a prefix of), its
         `GetPortStreamOutofline` calls (`mach event stream pid=P ...` lines, empty ones too) and the records they carried
         (the `records=` of those lines). All 0 when there is no connection. After a run that clicked, `records` is the
         events and notifications the app was sent.
backing  prints one informational line, which no verdict reads:
           APPLE_SKYLIGHT_BACKING app=APP windows=N frames=N opaque=yes|no
         for the frames the server published from the app's Mach window backings (the `mach backing frame
         pid=P wid=W ... opaque_pixels=N` debug lines): how many windows had one, how many there were, and whether any
         had a pixel that is not fully transparent. `windows=0 frames=0 opaque=no` when there is none.
pid      prints the app's pid, or nothing if it has no connection.
layout   prints one line, for the first app:
           APPLE_SKYLIGHT_LAYOUT app=APP pid=P letters=LETTERS expected=LETTERS
         `letters` is what the keys Q to P type without modifiers in the keyboard layout the app gave the server last, with a
         `-` for a key that types nothing (the `key translation layout pid=P letters=...` debug lines). It is `none` if the app
         gave none. `expected` is --expect-letters, or `none` without it. Exits 1 if letters were expected and are not there.
menu     prints one line, for a menu step the runner has just done:
           APPLE_SKYLIGHT_MENU label=LABEL onscreen=yes|no|unknown wid=W size=WxH
         for `aw-LABEL.json`: whether a window of the app's pid at level 101, an open menu, is on screen,
         and the front one's id and size (0 and 0x0 without one). `unknown` when there is no such list or no connection.
         `result --require-menus` checks the same thing for every label of MENU_STEPS, for the first app.
result   prints the last line of the run:
           APPLE_SKYLIGHT_RESULT ok reasons=none
           APPLE_SKYLIGHT_RESULT degraded reasons=startup,no-connection,not-visible,not-drawn,browser-not-visible,browser-not-drawn,
                                                   menu:LABEL,layout:LETTERS,unhandled:A+B   (on one line)
         `ok` only if every app's connection was made, its window is visible and drawn, and every `unhandled routine=`
         the server logged, whichever app asked, is one of the --expect-unhandled names (the runner's list of routines known
         to be missing). With more than one app the reasons about one name it, as in `textedit:not-drawn`.
         --startup-failed says that the runner did not see a window it waits for, so no input step ran (`startup`).
         --require-menus says that the menu steps ran: each label whose `menu` line does not have the state MENU_STEPS
         wants, `unknown` included, is a `menu:LABEL` of its own.
         --expect-letters says which keyboard layout the first app must have: any other, or none, is `layout:` with the
         letters it has.
         --require-browser says that Finder was to open a folder: its browser window must be visible and drawn as well.
"""
import argparse
import json
import re
import sys
from pathlib import Path

# The bundle ids as SkyLight sends them, which are lowercase.
BUNDLES = {"calculator": "com.apple.calculator", "textedit": "com.apple.textedit", "finder": "com.apple.finder",
           "dock": "com.apple.dock", "systemuiserver": "com.apple.systemuiserver",
           "controlcenter": "com.apple.controlcenter"}
MENU_LEVEL = 101  # kCGPopUpMenuWindowLevel
DOCK_LEVEL = 20  # kCGDockWindowLevel
STATUS_LEVEL = 25  # kCGStatusWindowLevel
# The runner's menu steps, in order, and whether a menu is on screen after each.
MENU_STEPS = {"menu-open": "yes", "menu-chosen": "no", "menu-reopened": "yes", "menu-basic": "no"}
UNHANDLED = re.compile(r"\bunhandled routine=([A-Za-z0-9_]+)")


def token(line, name):
    """The value of a `name=value` field of a log line, as a whole word."""
    match = re.search(r"(?:^|\s)%s=(\S+)" % re.escape(name), line)
    return match.group(1) if match else None


def app_pid(lines, name):
    """The pid of the first Mach connection of this app that the server logged, or None."""
    for line in lines:
        if "Mach connection" in line and token(line, "bundle") == BUNDLES[name]:
            pid = token(line, "pid")
            if pid is not None and pid.isdigit():
                return int(pid)
    return None


def listings(logdir, label=None):
    """The saved window lists, newest first, or only the one with this label."""
    found = []
    for path in sorted(Path(logdir).glob("aw-%s.json" % (label or "*"))):
        try:
            found.append((path.stat().st_mtime, path.name, json.loads(path.read_text())))
        except (OSError, ValueError):
            continue
    found.sort(key=lambda item: (item[0], item[1]), reverse=True)
    return [item[2] for item in found]


def any_window(_window):
    return True


def is_dock(window):
    """Whether a window of Dock's is at the level of the Dock."""
    return window.get("level") == DOCK_LEVEL


def is_status_item(window):
    """Whether a window is at the level of the items in the menu bar."""
    return window.get("level") == STATUS_LEVEL


def is_browser(window):
    """Whether a window of Finder's shows a folder. The desktop is below level 0 and the iCloud alert above it."""
    return window.get("level") == 0 and window.get("title") not in (None, "", "Go to Folder")


def largest_window(pid, lists, wanted, tie=lambda window: 0):
    """The pid's largest wanted window, visible or not, from the newest list that has one. Of several, the one with the largest
    `tie`."""
    for listing in lists:
        mine = [w for w in listing.get("windows", []) if w.get("owner_pid") == pid and wanted(w)]
        if mine:
            return max(mine, key=lambda w: (w["bounds"]["w"] * w["bounds"]["h"], tie(w)))
    return None


def count(lines, message, pid, wid):
    pattern = re.compile(r"%s pid=%d wid=%d(?:\s|$)" % (re.escape(message), pid, wid))
    return sum(1 for line in lines if pattern.search(line))


def observe(lines, logdir, app, wanted=any_window):
    name, _, label = app.partition("@")
    pid = app_pid(lines, name)
    choose = [wanted]
    if name == "dock":
        choose = [is_dock, lambda w: count(lines, "window flushed", pid, w["number"])]
    elif name in ("systemuiserver", "controlcenter"):
        choose = [is_status_item]
    window = largest_window(pid, listings(logdir, label), *choose) if pid is not None else None
    if window is None:
        return {"app": name, "pid": pid, "visible": False, "drawn": False, "frames": 0, "wid": 0, "size": "0x0",
                "ordered_in": False, "onscreen": False, "level": None, "title": ""}
    bounds = window["bounds"]
    wid = window["number"]
    frames = count(lines, "window flushed", pid, wid)
    uploaded = count(lines, "texture upload", pid, wid) > 0
    return {
        "app": name,
        "pid": pid,
        "visible": bool(window["onscreen"]) and bounds["w"] * bounds["h"] > 0,
        "drawn": frames >= 1 and uploaded,
        "frames": frames,
        "wid": wid,
        "size": "%dx%d" % (bounds["w"], bounds["h"]),
        "ordered_in": bool(window["ordered_in"]),
        "onscreen": bool(window["onscreen"]),
        "level": window.get("level"),
        "title": window.get("title") or "",
    }


def events_line(lines, app, pid):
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
    return "APPLE_SKYLIGHT_EVENTS app=%s wakes=%d fetches=%d records=%d" % (app, wakes, fetches, records)


def layout_letters(lines, pid):
    """What Q to P type in the last keyboard layout the pid gave the server, or `none`."""
    letters = "none"
    for line in lines if pid is not None else []:
        if "key translation layout " in line and token(line, "pid") == str(pid):
            letters = token(line, "letters") or "none"
    return letters


def yes(value):
    return "yes" if value else "no"


def backing_line(lines, app, pid):
    windows, frames, opaque = set(), 0, False
    if pid is not None:
        frame = re.compile(r"mach backing frame pid=%d wid=(\d+)\s.*?\bopaque_pixels=(\d+)" % pid)
        for line in lines:
            match = frame.search(line)
            if match:
                windows.add(int(match.group(1)))
                frames += 1
                opaque = opaque or int(match.group(2)) > 0
    return "APPLE_SKYLIGHT_BACKING app=%s windows=%d frames=%d opaque=%s" % (app, len(windows), frames, yes(opaque))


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


def window_line(seen, role=None):
    app, end = seen["app"], ""
    if role:
        app += " role=" + role
        end = " level=%s title=%s" % ("none" if seen["level"] is None else seen["level"], json.dumps(seen["title"]))
    return "APPLE_SKYLIGHT_WINDOW app=%s visible=%s drawn=%s frames=%d wid=%d size=%s ordered_in=%s onscreen=%s%s" % (
        app, yes(seen["visible"]), yes(seen["drawn"]), seen["frames"], seen["wid"], seen["size"],
        yes(seen["ordered_in"]), yes(seen["onscreen"]), end)


def result_line(lines, apps, expected, startup_failed, menus, browser=None, letters=None):
    """The verdict on `apps`, what observe() says of each. `menus` has the on-screen state of each menu step's label, and is
    empty if none is required; `browser` is what observe() says of Finder's browser window, if that is required; `letters` are
    those the first app's keyboard layout must have, if that is required."""
    reasons = []
    if startup_failed:
        reasons.append("startup")
    for seen in apps:
        about = "%s:" % seen["app"] if len(apps) > 1 else ""
        if seen["pid"] is None:
            reasons.append(about + "no-connection")
        if not seen["visible"]:
            reasons.append(about + "not-visible")
        if not seen["drawn"]:
            reasons.append(about + "not-drawn")
    if browser is not None:
        reasons += ["browser-not-" + state for state in ("visible", "drawn") if not browser[state]]
    reasons += ["menu:" + label for label, onscreen in menus.items() if onscreen != MENU_STEPS[label]]
    if letters and (got := layout_letters(lines, apps[0]["pid"])) != letters:
        reasons.append("layout:" + got)
    unexpected = sorted({m.group(1) for line in lines for m in [UNHANDLED.search(line)] if m} - set(expected))
    if unexpected:
        reasons.append("unhandled:" + "+".join(unexpected))
    return "APPLE_SKYLIGHT_RESULT %s reasons=%s" % ("degraded" if reasons else "ok", ",".join(reasons) or "none")


def known_app(text):
    if text.partition("@")[0] not in BUNDLES:
        raise argparse.ArgumentTypeError("%s is none of %s" % (text, ", ".join(BUNDLES)))
    return text


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("what", choices=["window", "events", "backing", "pid", "layout", "menu", "result"])
    ap.add_argument("wslog", type=Path)
    ap.add_argument("logdir", type=Path)
    ap.add_argument("--app", action="append", type=known_app, metavar="APP[@LABEL]")
    ap.add_argument("--label", default="menu-open")
    ap.add_argument("--expect-unhandled", action="append", default=[], metavar="NAME")
    ap.add_argument("--startup-failed", action="store_true")
    ap.add_argument("--require-menus", action="store_true")
    ap.add_argument("--require-browser", action="store_true")
    ap.add_argument("--expect-letters", metavar="LETTERS")
    args = ap.parse_args(argv)
    try:
        lines = args.wslog.read_text(errors="replace").splitlines()
    except OSError:
        lines = []
    apps = [observe(lines, args.logdir, app) for app in args.app or ["calculator"]]
    seen = apps[0]
    if args.what == "window" and seen["app"] == "finder":
        print(window_line(seen, "largest"))
        print(window_line(observe(lines, args.logdir, args.app[0], is_browser), "browser"))
    elif args.what == "window":
        print(window_line(seen))
    elif args.what == "events":
        print(events_line(lines, seen["app"], seen["pid"]))
    elif args.what == "backing":
        print(backing_line(lines, seen["app"], seen["pid"]))
    elif args.what == "pid":
        if seen["pid"] is not None:
            print(seen["pid"])
    elif args.what == "layout":
        got, wanted = layout_letters(lines, seen["pid"]), args.expect_letters
        print("APPLE_SKYLIGHT_LAYOUT app=%s pid=%s letters=%s expected=%s" % (
            seen["app"], "none" if seen["pid"] is None else seen["pid"], got, wanted or "none"))
        return int(bool(wanted) and got != wanted)
    elif args.what == "menu":
        print(menu_line(seen["pid"], args.logdir, args.label))
    else:
        steps = MENU_STEPS if args.require_menus else {}
        menus = {label: open_menu(seen["pid"], args.logdir, label)[0] for label in steps}
        browser = observe(lines, args.logdir, "finder", is_browser) if args.require_browser else None
        print(result_line(lines, apps, args.expect_unhandled, args.startup_failed, menus, browser, args.expect_letters))
    return 0


if __name__ == "__main__":
    sys.exit(main())
