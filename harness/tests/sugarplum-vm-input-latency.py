#!/usr/bin/env python3
"""How long an app takes to draw after a key or left button press, from the compositor's log.

Usage:
  sugarplum-vm-input-latency.py WSLOG PID
  sugarplum-vm-input-latency.py --self-test

WSLOG is a `windowserver.log` with `sugarplum_windowserver_base` at debug (the `input: key` and `input: button` lines). Prints one
line:

  APPLE_SKYLIGHT_LATENCY pid=P presses=N answered=N median_ms=N max_ms=N slow=N no_frame=N

A press is answered by the pid's first `window flushed` line after it, if that comes before the next press. `median_ms`, `max_ms`
and `slow` (answers that took 900 ms or more) are over the answered presses, and the first two are `none` without any.
`no_frame` counts the presses with no frame before the next one or the end of the log: keys typed faster than the app draws,
Shift, and clicks that change nothing. Many `slow` ones near 1000 or 2000 ms are what a semaphore nobody signals looks like
(`ReenableUpdateForConnectionSync`, docs/internals/windowserver-mig.md).

Two limits. A key press names the process it went to, and those of other processes are left out; a button press names none, so
every left press in the log counts. And only the first frame is measured: a button that highlights at once and changes the
display a second later is answered at once. Stdlib only.
"""
import argparse
import re
import statistics
import sys
from datetime import datetime
from pathlib import Path

SLOW_MS = 900
BTN_LEFT = 272
LINE = re.compile(
    r"^(?P<time>\S+)\s+[A-Z]+ \S+: (?:"
    r"button code=(?P<button>\d+) pressed=true\b|"
    r"key code=\d+ pressed=true pid=(?P<key_pid>\d+)\b|"
    r"window flushed pid=(?P<frame_pid>\d+)\s)"
)


def measure(lines, pid):
    """The milliseconds to the first frame of each answered press, and how many presses had none."""
    answers, no_frame, pressed = [], 0, None
    for line in lines:
        match = LINE.match(line)
        if match is None:
            continue
        at = datetime.fromisoformat(match["time"].replace("Z", "+00:00"))
        if match["frame_pid"] is not None:
            if pressed is not None and int(match["frame_pid"]) == pid:
                answers.append((at - pressed).total_seconds() * 1000)
                pressed = None
            continue
        ours = int(match["key_pid"]) == pid if match["key_pid"] is not None else int(match["button"]) == BTN_LEFT
        if ours:
            no_frame += pressed is not None
            pressed = at
    return answers, no_frame + (pressed is not None)


def report(lines, pid):
    answers, no_frame = measure(lines, pid)
    median, slowest = ("%.0f" % f(answers) if answers else "none" for f in (statistics.median, max))
    return "APPLE_SKYLIGHT_LATENCY pid=%d presses=%d answered=%d median_ms=%s max_ms=%s slow=%d no_frame=%d" % (
        pid, len(answers) + no_frame, len(answers), median, slowest, sum(ms >= SLOW_MS for ms in answers), no_frame)


def self_test():
    def at(ms, text):
        return "2026-12-23T08:52:%02d.%03d000Z %s" % (ms // 1000, ms % 1000, text)

    def button(ms, code=272, pressed="true"):
        return at(ms, "DEBUG sugarplum_windowserver_base::input: button code=%d pressed=%s" % (code, pressed))

    def key(ms, pid=89, pressed="true"):
        return at(ms, "DEBUG sugarplum_windowserver_base::input: key code=9 pressed=%s pid=%d" % (pressed, pid))

    def frame(ms, pid=89):
        return at(ms, " INFO sugarplum_windowserver_base::operations::frames: window flushed pid=%d wid=100 pos=(171,51) size=232x321 seq=8" % pid)

    def check(what, lines, expected):
        got = report(lines, 89)
        want = "APPLE_SKYLIGHT_LATENCY pid=89 " + expected
        if got != want:
            sys.exit("FAIL %s\n  expected %s\n  got      %s" % (what, want, got))

    check("an empty log", [], "presses=0 answered=0 median_ms=none max_ms=none slow=0 no_frame=0")
    check("frames without a press, and lines of no interest", [frame(1), "", "no time here", at(2, "DEBUG x: pointer at 1,2")],
          "presses=0 answered=0 median_ms=none max_ms=none slow=0 no_frame=0")
    check("a click and a key, the second frame of each not counted",
          [button(0), button(80, pressed="false"), frame(100), frame(500), key(1000), frame(1020), key(1100, pressed="false")],
          "presses=2 answered=2 median_ms=60 max_ms=100 slow=0 no_frame=0")
    check("the slow bound", [key(0), frame(899), key(1000), frame(1900), key(2000), frame(4100)],
          "presses=3 answered=3 median_ms=900 max_ms=2100 slow=2 no_frame=0")
    check("presses that got no frame, one before a press and one at the end", [key(0), key(100), frame(150), button(200)],
          "presses=3 answered=1 median_ms=50 max_ms=50 slow=0 no_frame=2")
    check("no answers at all", [key(0)], "presses=1 answered=0 median_ms=none max_ms=none slow=0 no_frame=1")
    # Pid 890 starts with 89, and code 273 is the right button.
    check("other processes and buttons", [key(0, pid=890), button(10, code=273), key(20), frame(30, pid=890), key(40, pid=34), frame(60)],
          "presses=1 answered=1 median_ms=40 max_ms=40 slow=0 no_frame=0")
    print("sugarplum-vm-input-latency self-test: ok")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("wslog", type=Path, nargs="?")
    ap.add_argument("pid", type=int, nargs="?")
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()
    if args.self_test:
        self_test()
        return
    if args.pid is None:
        ap.error("WSLOG and PID are required")
    print(report(args.wslog.read_text(errors="replace").splitlines(), args.pid))


if __name__ == "__main__":
    main()
