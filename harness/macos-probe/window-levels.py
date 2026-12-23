#!/usr/bin/env python3
"""Show where Big Sur's WindowServer puts a window when its level changes, or when it is ordered against a window of
another level, and check it against what was measured on December 23, 2026 (#127).

Runs in the Big Sur guest, in the logged-in session. It needs neither the probe nor any file next to it:
  harness/vm/vm-ssh.sh --vm bigsur 'python3 -I -' < harness/macos-probe/window-levels.py

It opens a few small windows of its own (never drawn into) and releases them on every exit path; other apps' windows are
not touched or listed. Python 3.8, standard library only. Takes about 20 seconds.

Prints one line per case, `ok` or `BAD`, with the stack front to back as `window:level`, and at the end
`WINDOW_LEVELS ok` (exit 0) or `WINDOW_LEVELS FAILED n` (exit 1). Exit 2: no connection or a call failed.

What it shows:
  - The stack is always sorted by level.
  - A window whose level changes goes to the top of its new level, up or down, with SLSSetWindowLevel and in a
    transaction alike. The level it already has moves nothing.
  - An order against a window of another level stays in the window's own level: at its top if the other window is higher,
    at its bottom if it is lower, for modes 1 (above) and -1 (below) alike.
  - In an ordering group, windows attached above go over their parent in the order they were attached, each with what
    is attached to it. One attached below goes under everything of the group so far, also when its parent is attached
    itself.
  - A level change can move other windows of the group, but only those already at the new level: if one of them belongs
    above the window that changed, all of them go to the top of the level with it, in group order. Otherwise only the
    window itself goes there. Windows of the group at other levels stay where they are.
  - A group order puts an attached window directly above or below its parent, then in its own level: one attached above a
    lower parent lands at the bottom of its level. A sibling of another level in between does not get in the way.
  - A group order to the front goes to the top of the group's lowest level, and one to the back to the bottom of its
    highest: with a child of a lower level, "front" leaves the parent at the bottom of its own level.
"""
import ctypes
import signal
import sys
import time
from ctypes import POINTER, byref, c_double, c_float, c_int, c_void_p

SKYLIGHT = "/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight"
CORE_FOUNDATION = "/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation"
BUFFERED = 2  # kCGSBackingBuffered
OUT, ABOVE, BELOW = 0, 1, -1
SETTLE = 0.1  # seconds before the stack is read
MAX_WINDOWS = 64

# The windows of each part and their levels, bottom first: each is ordered to the top of its level in turn.
LEVELS = {"P": -1, "Q": -1, "A": 0, "B": 0, "C": 0, "X": 3, "Y": 3}
START = "YXCBAQP"

# window, new level, the stack afterwards (front to back)
LEVEL_CASES = [
    ("A", 3, "AYXCBQP"),
    ("B", 3, "BYXCAQP"),
    ("C", 3, "CYXBAQP"),
    ("A", -1, "YXCBAQP"),
    ("B", -1, "YXCABQP"),
    ("C", -1, "YXBACQP"),
    ("X", 0, "YXCBAQP"),
    ("Y", 0, "XYCBAQP"),
    ("P", 0, "YXPCBAQ"),
    ("Q", 0, "YXQCBAP"),
    # The level it has.
    ("A", 0, START),
    ("B", 0, START),
    ("C", 0, START),
    # Levels no other window has.
    ("A", 1, "YXACBQP"),
    ("C", -5, "YXBAQPC"),
    ("B", 5, "BYXCAQP"),
]
# window, the level it goes to and comes back from, the stack afterwards
RETURN_CASES = [("A", 3, "YXACBQP"), ("C", -1, "YXCBAQP"), ("B", 3, "YXBCAQP")]
# window, mode, relative window (of another level), the stack afterwards
ORDER_CASES = [
    ("A", ABOVE, "X", "YXACBQP"),
    ("A", ABOVE, "Y", "YXACBQP"),
    ("A", BELOW, "X", "YXACBQP"),
    ("A", BELOW, "Q", "YXCBAQP"),
    ("A", BELOW, "P", "YXCBAQP"),
    ("A", ABOVE, "Q", "YXCBAQP"),
    ("C", BELOW, "P", "YXBACQP"),
    ("C", ABOVE, "P", "YXBACQP"),
    ("X", BELOW, "A", "YXCBAQP"),
    ("X", ABOVE, "A", "YXCBAQP"),
    ("Q", ABOVE, "B", "YXCBAQP"),
]
# window, the level it gets while it is ordered out, the stack once it is ordered in again
ORDERED_OUT_CASES = [("A", 3, "AYXCBQP"), ("C", -1, "YXBACQP")]


def level(name, to):
    return ("level", name, to)


def group(name, mode, relative=None):
    return ("group", name, mode, relative)


# Per set of windows: their levels (bottom first, as LEVELS), the stack they start in, and the cases. A case is the
# attachments (parent, child, mode) in the order they are made, then the steps, with the stack after each (None: not
# recorded). Every case has new windows, so that no group is left from the one before.
GROUP_CASES = [
    ({"P": -1, "A": 0, "B": 0, "C": 0, "X": 3}, "XCBAP", [
        ([("A", "C", ABOVE)], [(level("A", 3), "AXCBP")]),
        ([("A", "C", ABOVE)], [(level("A", -1), "XCBAP")]),
        ([("A", "C", ABOVE)], [(level("A", 0), "XCBAP")]),
        ([("A", "C", ABOVE)], [(level("C", 3), "CXBAP"), (group("A", ABOVE), "XCABP")]),
        ([("A", "C", ABOVE)], [(level("C", -1), "XBACP"), (group("A", ABOVE), "XBACP")]),
        ([("A", "C", ABOVE)], [(group("A", ABOVE), "XCABP")]),
        ([("A", "C", ABOVE)], [(group("A", BELOW), "XBCAP")]),
        ([("A", "C", ABOVE)], [(group("A", ABOVE, "X"), "XCABP")]),
        ([("A", "X", ABOVE)], [(level("A", 3), "XACBP")]),
        ([("A", "X", ABOVE)], [(level("A", -1), "XCBAP")]),
        ([("A", "X", ABOVE)], [(level("A", 0), "XCBAP")]),
        ([("A", "X", ABOVE)], [(level("X", 3), "XCBAP"), (group("A", ABOVE), "XACBP")]),
        ([("A", "X", ABOVE)], [(level("X", -1), "CBAXP"), (group("A", ABOVE), "CBAXP")]),
        ([("A", "X", ABOVE)], [(group("A", ABOVE), "XACBP")]),
        ([("A", "X", ABOVE)], [(group("A", BELOW), "XACBP")]),
        ([("A", "X", ABOVE)], [(group("A", ABOVE, "B"), "XCABP")]),
        ([("B", "A", BELOW)], [(level("B", 3), "BXCAP")]),
        ([("B", "A", BELOW)], [(level("B", -1), "XCABP")]),
        ([("B", "A", BELOW)], [(level("B", 0), "XCBAP")]),
        ([("B", "A", BELOW)], [(level("A", 3), "AXCBP"), (group("B", ABOVE), "XABCP")]),
        ([("B", "A", BELOW)], [(level("A", -1), "XCBAP"), (group("B", ABOVE), "XCBAP")]),
        ([("B", "A", BELOW)], [(group("B", ABOVE), "XBACP")]),
        ([("B", "A", BELOW)], [(group("B", BELOW), "XCBAP")]),
        ([("B", "A", BELOW)], [(group("B", ABOVE, "X"), "XBACP")]),
    ]),
    ({"P": -1, "Q": -1, "A": 0, "B": 0, "C": 0, "X": 3, "Y": 3, "Z": 3}, "ZYXCBAQP", [
        ([("A", "X", ABOVE)], [(level("A", 3), "XAZYCBQP")]),
        ([("A", "Y", ABOVE)], [(level("A", 3), "YAZXCBQP")]),
        ([("A", "Z", ABOVE)], [(level("A", 3), "ZAYXCBQP")]),
        ([("A", "Y", BELOW)], [(level("A", 3), "AZYXCBQP")]),
        ([("A", "X", ABOVE), ("A", "Z", ABOVE)], [(level("A", 3), "ZXAYCBQP")]),
        ([("A", "X", ABOVE), ("X", "Z", ABOVE)], [(level("A", 3), "ZXAYCBQP")]),
        ([("A", "P", ABOVE)], [(level("A", -1), "ZYXCBPAQ")]),
        ([("A", "Q", ABOVE)], [(level("A", -1), "ZYXCBQAP")]),
        ([("A", "P", BELOW)], [(level("A", -1), "ZYXCBAQP")]),
        ([("A", "X", ABOVE)], [(level("X", 0), "ZYXCBAQP")]),
        ([("A", "X", BELOW)], [(level("X", 0), "ZYAXCBQP")]),
        ([("B", "X", ABOVE)], [(level("X", 0), "ZYXCBAQP")]),
        ([("B", "X", BELOW)], [(level("X", 0), "ZYBXCAQP")]),
        ([("B", "P", ABOVE)], [(level("P", 0), "ZYXPCBAQ")]),
        ([("B", "P", BELOW)], [(level("P", 0), "ZYXBPCAQ")]),
        ([("A", "C", ABOVE)], [(level("A", 3), None), (level("A", 0), "ZYXCABQP")]),
        ([("B", "C", ABOVE)], [(level("C", 3), None), (level("C", 0), "ZYXCBAQP")]),
        ([("A", "C", ABOVE)], [(level("A", 3), None), (level("C", 3), "CAZYXBQP")]),
        ([("B", "C", ABOVE)], [(level("C", 3), None), (level("B", 3), "CBZYXAQP")]),
    ]),
    ({"Q": -1, "A": 0, "B": 0, "C": 0, "D": 0, "E": 0, "X": 3, "Y": 3, "Z": 3}, "ZYXEDCBAQ", [
        ([("A", "X", BELOW), ("A", "C", ABOVE)], [(level("X", 0), "ZYCAXEDBQ")]),
        ([("A", "C", ABOVE), ("C", "X", BELOW)], [(level("X", 0), "ZYCAXEDBQ")]),
        ([("A", "B", ABOVE), ("A", "X", ABOVE)], [(level("X", 0), "ZYXEDCBAQ")]),
        ([("A", "X", ABOVE), ("A", "C", ABOVE)], [(level("X", 0), "ZYCXAEDBQ")]),
        ([("A", "C", ABOVE), ("C", "X", ABOVE)], [(level("X", 0), "ZYXEDCBAQ")]),
        ([("A", "X", ABOVE), ("X", "B", ABOVE)], [(level("X", 0), "ZYBXAEDCQ")]),
        ([("A", "Z", ABOVE), ("A", "X", ABOVE)], [(level("A", 3), "XZAYEDCBQ")]),
        ([("A", "X", ABOVE), ("A", "Y", BELOW)], [(level("A", 3), "XAYZEDCBQ")]),
        ([("A", "C", ABOVE)], [(level("A", 0), "ZYXEDCBAQ")]),
        ([("B", "X", ABOVE), ("B", "D", ABOVE)], [(group("B", ABOVE, "A"), "ZYXECDBAQ")]),
        ([("B", "D", ABOVE), ("B", "X", ABOVE)], [(group("B", ABOVE, "A"), "ZYXECDBAQ")]),
        ([("B", "X", ABOVE), ("B", "E", ABOVE), ("B", "D", ABOVE)], [(group("B", ABOVE, "A"), "ZYXCDEBAQ")]),
        ([("D", "Q", BELOW), ("D", "A", BELOW)], [(group("D", BELOW, "C"), "ZYXECDABQ")]),
        ([("B", "X", ABOVE)], [(group("B", ABOVE, "D"), "ZYXEBDCAQ")]),
        ([("D", "Q", ABOVE)], [(group("D", BELOW, "B"), "ZYXECBDAQ")]),
    ]),
]


class Rect(ctypes.Structure):
    _fields_ = [("x", c_double), ("y", c_double), ("w", c_double), ("h", c_double)]


class Failure(Exception):
    pass


def check(name, error):
    if error:
        raise Failure("%s returned %d" % (name, error))


def bind(library, name, restype, *argtypes):
    function = getattr(library, name)
    function.restype = restype
    function.argtypes = argtypes
    return function


class SkyLight:
    """The few calls used here. Every signature is declared: ctypes would cut an undeclared pointer to 32 bits."""

    def __init__(self):
        library = ctypes.CDLL(SKYLIGHT)
        self.main_connection = bind(library, "SLSMainConnectionID", c_int)
        self.region = bind(library, "CGSNewRegionWithRect", c_int, POINTER(Rect), POINTER(c_void_p))
        self.release_region = bind(library, "CGSReleaseRegion", c_int, c_void_p)
        self.new_window = bind(
            library, "SLSNewWindow", c_int, c_int, c_int, c_float, c_float, c_void_p, POINTER(c_int)
        )
        self.release_window = bind(library, "SLSReleaseWindow", c_int, c_int, c_int)
        self.order = bind(library, "SLSOrderWindow", c_int, c_int, c_int, c_int, c_int)
        self.set_level = bind(library, "SLSSetWindowLevel", c_int, c_int, c_int, c_int)
        self.get_level = bind(library, "SLSGetWindowLevel", c_int, c_int, c_int, POINTER(c_int))
        self.on_screen = bind(
            library, "SLSGetOnScreenWindowList", c_int, c_int, c_int, c_int, POINTER(c_int), POINTER(c_int)
        )
        self.attach = bind(library, "SLSAddWindowToWindowOrderingGroup", c_int, c_int, c_int, c_int, c_int)
        self.transaction = bind(library, "SLSTransactionCreate", c_void_p, c_int)
        self.txn_level = bind(library, "SLSTransactionSetWindowLevel", None, c_void_p, c_int, c_int)
        self.txn_group = bind(library, "SLSTransactionOrderWindowGroup", None, c_void_p, c_int, c_int, c_int)
        self.txn_commit = bind(library, "SLSTransactionCommit", c_int, c_void_p, c_int)
        self.release = bind(ctypes.CDLL(CORE_FOUNDATION), "CFRelease", None, c_void_p)


class Windows:
    """This script's windows by name, all of one connection."""

    def __init__(self, sky):
        self.sky = sky
        self.cid = sky.main_connection()
        if not self.cid:
            raise Failure("no WindowServer connection: run it in the logged-in session")
        self.numbers = {}

    def open(self, levels):
        rect, region = Rect(0, 0, 200, 120), c_void_p()
        check("CGSNewRegionWithRect", self.sky.region(byref(rect), byref(region)))
        try:
            for index, (name, level) in enumerate(levels.items()):
                number, offset = c_int(), 30 * index
                error = self.sky.new_window(self.cid, BUFFERED, 100 + offset, 120 + offset, region, byref(number))
                check("SLSNewWindow", error)
                self.numbers[name] = number.value
                self.set_level(name, level)
                self.order(name, ABOVE)
        finally:
            self.sky.release_region(region)

    def close(self):
        """Release every window, also after one could not be."""
        while self.numbers:
            _, number = self.numbers.popitem()
            self.sky.release_window(self.cid, number)

    def reset(self, levels):
        """Put the open windows back as `open` left them."""
        for name in levels:
            self.order(name, OUT)
        for name, level in levels.items():
            self.set_level(name, level)
        for name in levels:
            self.order(name, ABOVE)

    def order(self, name, mode, relative=None):
        other = self.numbers[relative] if relative else 0
        check("SLSOrderWindow", self.sky.order(self.cid, self.numbers[name], mode, other))

    def set_level(self, name, level):
        check("SLSSetWindowLevel", self.sky.set_level(self.cid, self.numbers[name], level))

    def attach(self, parent, child, ordering):
        error = self.sky.attach(self.cid, self.numbers[parent], self.numbers[child], ordering)
        check("SLSAddWindowToWindowOrderingGroup", error)

    def in_transaction(self, add, *args):
        """Commit a transaction with the one operation `add(transaction, *args)`, and wait for it."""
        transaction = self.sky.transaction(self.cid)
        if not transaction:
            raise Failure("SLSTransactionCreate returned NULL")
        try:
            add(transaction, *args)
            # Its result means nothing: it is not 0 for a transaction that was applied.
            self.sky.txn_commit(transaction, 1)
        finally:
            self.sky.release(transaction)

    def set_level_in_transaction(self, name, level):
        self.in_transaction(self.sky.txn_level, self.numbers[name], level)

    def order_group(self, name, mode, relative):
        other = self.numbers[relative] if relative else 0
        self.in_transaction(self.sky.txn_group, self.numbers[name], mode, other)

    def stack(self):
        """This connection's windows on screen, front to back, as (name, level)."""
        time.sleep(SETTLE)
        found, count = (c_int * MAX_WINDOWS)(), c_int()
        error = self.sky.on_screen(self.cid, self.cid, MAX_WINDOWS, found, byref(count))
        check("SLSGetOnScreenWindowList", error)
        names = {number: name for name, number in self.numbers.items()}
        stack = []
        for number in found[:count.value]:
            level = c_int()
            check("SLSGetWindowLevel", self.sky.get_level(self.cid, number, byref(level)))
            stack.append((names.get(number, str(number)), level.value))
        return stack


class Report:
    def __init__(self):
        self.failed = 0

    def case(self, what, stack, expected, levels):
        """Print a case. `expected` names the windows front to back, `levels` has the level each must have."""
        wanted = [(name, levels[name]) for name in expected]
        text = " ".join("%s:%d" % window for window in stack)
        if stack == wanted:
            print("ok   %-52s front> %s" % (what, text), flush=True)
            return
        self.failed += 1
        wanted_text = " ".join("%s:%d" % window for window in wanted)
        print("BAD  %-52s front> %s   expected %s" % (what, text, wanted_text), flush=True)


def level_cases(windows, report):
    windows.open(LEVELS)
    report.case("baseline", windows.stack(), START, LEVELS)
    for how, set_level in (("direct", windows.set_level), ("txn", windows.set_level_in_transaction)):
        for name, level, expected in LEVEL_CASES:
            windows.reset(LEVELS)
            set_level(name, level)
            what = "%s %s %d -> %d" % (how, name, LEVELS[name], level)
            report.case(what, windows.stack(), expected, dict(LEVELS, **{name: level}))
    for name, level, expected in RETURN_CASES:
        windows.reset(LEVELS)
        windows.set_level(name, level)
        windows.set_level(name, LEVELS[name])
        what = "direct %s %d -> %d -> %d" % (name, LEVELS[name], level, LEVELS[name])
        report.case(what, windows.stack(), expected, LEVELS)
    for name, mode, relative, expected in ORDER_CASES:
        windows.reset(LEVELS)
        windows.order(name, mode, relative)
        report.case("order %s mode %d rel %s" % (name, mode, relative), windows.stack(), expected, LEVELS)
    for name, level, expected in ORDERED_OUT_CASES:
        windows.reset(LEVELS)
        windows.order(name, OUT)
        windows.set_level(name, level)
        windows.order(name, ABOVE)
        what = "%s out, level %d, in" % (name, level)
        report.case(what, windows.stack(), expected, dict(LEVELS, **{name: level}))
    windows.close()


def group_cases(windows, report):
    for base, start, cases in GROUP_CASES:
        windows.open(base)
        report.case("baseline", windows.stack(), start, base)
        windows.close()
        for attachments, steps in cases:
            windows.open(base)
            sides = []
            for parent, child, mode in attachments:
                windows.attach(parent, child, mode)
                sides.append("%s %s %s" % (child, "above" if mode == ABOVE else "below", parent))
            levels, done = dict(base), ", ".join(sides) + ":"
            for step, expected in steps:
                if step[0] == "level":
                    _, name, to = step
                    windows.set_level(name, to)
                    done += " %s %d -> %d" % (name, levels[name], to)
                    levels[name] = to
                else:
                    _, name, mode, relative = step
                    windows.order_group(name, mode, relative)
                    done += " group %s mode %d rel %s" % (name, mode, relative or 0)
                if expected:
                    report.case(done, windows.stack(), expected, levels)
                else:
                    time.sleep(SETTLE)
            windows.close()


def main():
    def stop(number, _frame):
        raise SystemExit(128 + number)

    for number in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(number, stop)
    report = Report()
    windows = None
    try:
        windows = Windows(SkyLight())
        level_cases(windows, report)
        group_cases(windows, report)
    except (Failure, OSError, AttributeError) as error:
        print("window-levels: %s" % error, file=sys.stderr)
        return 2
    finally:
        if windows:
            windows.close()
    if report.failed:
        print("WINDOW_LEVELS FAILED %d" % report.failed)
        return 1
    print("WINDOW_LEVELS ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
