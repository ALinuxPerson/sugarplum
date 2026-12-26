#!/usr/bin/env python3
# Reads a window list file that `sugarplum-windowserver window-list` had the compositor write (stdlib only) and answers
# questions about one app's windows, for the runners that assert on state instead of pixels
# (`just vm-test textedit-windows`, `paired`, `dock-launch`). The windows counted are those that are on screen as an app window: ordered
# in, in the "below_dock" tier (levels under the Dock's) and not a menu bar image. Window numbers are never
# assumed; a runner learns them from the list.
#
#   sugarplum-vm-window-state.py windows --pid PID FILE      one line per window of PID, front to back: `wid x y w h`
#   sugarplum-vm-window-state.py present --wid WID --pid PID FILE   exit 0 if the window is one of PID's
#   sugarplum-vm-window-state.py new --known "W1 W2" --pid PID FILE   PID's windows that are not in the known list
#   sugarplum-vm-window-state.py above --wid WID --pid PID FILE     print the number of the app window (of any
#                                                            process) directly above WID in the stacking order;
#                                                            exit 1 if there is none or WID is not on screen
#   sugarplum-vm-window-state.py covered --wid WID --pid PID FILE   print the number of the frontmost app window (of any
#                                                            process) in front of WID whose bounds contain all of
#                                                            WID's; exit 1 if there is none, and 2 if WID is not a
#                                                            window of PID on screen. Only bounds count: not
#                                                            transparency, nor several windows that hide it together
#   sugarplum-vm-window-state.py level --wid WID --pid PID FILE     print the level of one of PID's windows
#   sugarplum-vm-window-state.py front FILE                  `PID WID` of the front app window at level 0, of any process;
#                                                            exit 1 if there is none
# Exit codes: 0 true, 1 false, 2 usage, an unreadable file or (covered) no such window on screen.
import argparse
import json
import sys


def app_windows(listing):
    """Every app window on screen, front to back, as dicts of the list's fields."""
    found = []
    for win in listing.get("windows", []):
        if win.get("menu_bar_image") or not win.get("ordered_in") or win.get("tier") != "below_dock":
            continue
        found.append(win)
    return found


def owned(windows, pid):
    return [win for win in windows if win.get("owner_pid") == pid]


def line(win):
    bounds = win["bounds"]
    return f"{win['number']} {bounds['x']} {bounds['y']} {bounds['w']} {bounds['h']}"


def contains(outer, inner):
    """Whether the bounds of one window contain all of another's."""
    a, b = outer["bounds"], inner["bounds"]
    return (
        a["x"] <= b["x"]
        and a["y"] <= b["y"]
        and a["x"] + a["w"] >= b["x"] + b["w"]
        and a["y"] + a["h"] >= b["y"] + b["h"]
    )


def main(argv):
    parser = argparse.ArgumentParser()
    parser.add_argument("command", choices=["windows", "present", "new", "above", "covered", "level", "front"])
    parser.add_argument("--wid", type=int)
    parser.add_argument("file")
    parser.add_argument("--pid", type=int, help="required, except by front")
    parser.add_argument("--known", default="")
    args = parser.parse_args(argv)
    if args.pid is None and args.command != "front":
        parser.error("this command needs --pid")
    try:
        with open(args.file, encoding="utf-8") as handle:
            listing = json.load(handle)
    except (OSError, ValueError) as error:
        print(f"window state: cannot read {args.file}: {error}", file=sys.stderr)
        return 2
    everything = app_windows(listing)
    if args.command == "front":
        for win in everything:
            if win.get("level") == 0:
                print(win["owner_pid"], win["number"])
                return 0
        return 1
    mine = owned(everything, args.pid)
    if args.command == "windows":
        for win in mine:
            print(line(win))
        return 0
    if args.command == "new":
        known = {int(item) for item in args.known.split()}
        fresh = [win for win in mine if win["number"] not in known]
        for win in fresh:
            print(line(win))
        return 0 if fresh else 1
    if args.wid is None:
        print("window state: this command needs a window number", file=sys.stderr)
        return 2
    if args.command == "present":
        return 0 if any(win["number"] == args.wid for win in mine) else 1
    if args.command == "level":
        levels = [win["level"] for win in mine if win["number"] == args.wid]
        if not levels:
            return 1
        print(levels[0])
        return 0
    if args.command == "covered":
        target = next((win for win in mine if win["number"] == args.wid), None)
        if target is None:
            print(f"window state: window {args.wid} of process {args.pid} is not on screen", file=sys.stderr)
            return 2
        for win in everything[:everything.index(target)]:
            if contains(win, target):
                print(win["number"])
                return 0
        return 1
    numbers = [win["number"] for win in everything]
    if args.wid not in numbers or numbers.index(args.wid) == 0:
        return 1
    print(numbers[numbers.index(args.wid) - 1])
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
