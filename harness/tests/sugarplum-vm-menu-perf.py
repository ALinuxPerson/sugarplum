#!/usr/bin/env python3
"""Menu bar latency from a compositor log, for `just vm-test menu-perf`.

sugarplum-vm-menu-perf.py [options] WAYLAND_LOG [SKYLIGHT_LOG]

Two things are measured, both from the compositor's own timestamps, so the test
script's timing and the SSH round trips do not matter.

Open latency: a left button press with the pointer in the menu bar (y < 24)
starts a measurement. The first window created after it is the menu. The report
gives the time from the press to that window being created, ordered in, and
flushed with real content (larger than the 1x1 placeholder). Only the last is
what a user sees. AppKit keeps a menu's window, so after the first open the menu is not
created again: ordering the window in is then the moment it shows, because its last frame
is still on the compositor and an unchanged menu publishes no new one.

Hover lag: while a menu is open the test sweeps the pointer over its items. The
longest run of pointer moves less than 150 ms apart (at least 20 of them) is the
sweep. Rows change every ~100 ms, so the menu window should be flushed about as
often. The report gives the gaps between its flushes across the sweep. A long gap
means a highlight reached the screen late.

The log needs the compositor at debug for `sugarplum_windowserver_base`, which
logs `pointer at`, `button` and the window requests. With a SkyLight log, the
`opening menu from the menu bar` lines add how long the app took to start
tracking.

With --bar-sweep the log starts with a click on a title and then the pointer moves along the bar
with no button down. Each other title's menu must open, within the budget of the pointer reaching it.

With --rapid the log is one burst of menu bar clicks with no wait between them. A click that
finds a menu open must close it and open its own title's, and a click replaced by a newer one
before its menu opened may be dropped. The report gives how long after the last click the last
menu showed, which is zero lag when the menus keep up and grows with every click they fall behind.

Exit status: 0 within budget, 1 over budget or too few measurements, 2 usage.
"""

import argparse
import math
import re
import sys
from pathlib import Path

ANSI = re.compile(r"\x1b\[[0-9;]*m")
STAMP = re.compile(r"^(\d{4})-(\d\d)-(\d\d)T(\d\d):(\d\d):(\d\d\.\d+)Z")
POINTER = re.compile(r"pointer at (-?\d+),(-?\d+)")
BUTTON = re.compile(r"\bbutton code=(\d+) pressed=(true|false)")
CREATED = re.compile(r"window created pid=(\d+) wid=(\d+)")
ORDERED = re.compile(r"window ordered pid=\d+ wid=(\d+) place=(\d+)")
FLUSHED = re.compile(r"window flushed pid=\d+ wid=(\d+) pos=\((-?\d+),(-?\d+)\) size=(\d+)x(\d+)")
RELEASED = re.compile(r"window released pid=\d+ wid=(\d+)")
OPENING = re.compile(r"opening menu from the menu bar.*?queued_us=(\d+).*?scan_us=(\d+)")
BTN_LEFT = 272
MENU_BAR_HEIGHT = 24
# A click that makes no window within this long is a menu that never opened.
GIVE_UP_S = 10.0
# A menu whose open began before the last click may still be ordered in this long after it.
IN_FLIGHT_S = 0.15
BURST_GAP_S = 0.15
MIN_BURST = 20


def seconds(line):
    match = STAMP.match(line)
    if not match:
        return None
    year, month, day, hour, minute, rest = match.groups()
    days = int(year) * 372 + int(month) * 31 + int(day)
    return days * 86400 + int(hour) * 3600 + int(minute) * 60 + float(rest)


def percentile(values, fraction):
    ordered = sorted(values)
    return ordered[max(math.ceil(fraction * len(ordered)) - 1, 0)]


class Menu:
    def __init__(self, clicked, point, line=0):
        self.line = line
        self.clicked = clicked
        self.point = point
        self.wid = None
        self.created = self.ordered = self.visible = None
        self.rect = None
        self.flushes = []
        self.hover = []

    def inside(self, x, y):
        if self.rect is None:
            return False
        left, top, width, height = self.rect
        return left <= x < left + width and top <= y < top + height

    def open_ms(self):
        return None if self.visible is None else (self.visible - self.clicked) * 1000

    def sweep(self):
        """The longest run of quick pointer moves over the menu, or None."""
        best, run = [], []
        for stamp in self.hover:
            if run and stamp - run[-1] > BURST_GAP_S:
                run = []
            run.append(stamp)
            if len(run) > len(best):
                best = list(run)
        return best if len(best) >= MIN_BURST else None

    def gaps_ms(self):
        run = self.sweep()
        if run is None:
            return None
        points = [run[0], *(t for t in self.flushes if run[0] < t < run[-1]), run[-1]]
        return [(b - a) * 1000 for a, b in zip(points, points[1:])]


def read_menus(lines, first_line=0):
    """The menus opened from the menu bar. All lines are read, so windows AppKit kept from earlier
    opens are known, but only menus clicked at or after `first_line` (counted from 0) are returned."""
    menus, pending, current = [], None, None
    pointer = (0, 0)
    # AppKit keeps a menu's window and orders it in again on the next open, so the later opens
    # create nothing. `shown` holds the windows that were menus and the last size each flushed.
    shown = {}
    for number, raw in enumerate(lines):
        line = ANSI.sub("", raw)
        stamp = seconds(line)
        if stamp is None:
            continue
        if pending and stamp - pending.clicked > GIVE_UP_S:
            menus.append(pending)
            pending = None
        # What each window last showed, whoever was following it then.
        if (match := FLUSHED.search(line)) and int(match[1]) in shown:
            shown[int(match[1])] = tuple(int(match[n]) for n in range(2, 6))
        if match := POINTER.search(line):
            pointer = (int(match[1]), int(match[2]))
            if current and current.visible is not None and current.inside(*pointer):
                current.hover.append(stamp)
        elif match := BUTTON.search(line):
            if (
                int(match[1]) == BTN_LEFT
                and match[2] == "true"
                and pending is None
                and pointer[1] < MENU_BAR_HEIGHT
            ):
                # A press in the bar ends whatever menu was being followed and starts a new measurement.
                current = None
                pending = Menu(stamp, pointer, number)
        elif match := CREATED.search(line):
            shown.setdefault(int(match[2]), None)
            if pending:
                pending.wid, pending.created = int(match[2]), stamp
                current, pending = pending, None
                menus.append(current)
        elif pending and (match := ORDERED.search(line)) and match[2] == "1" and int(match[1]) in shown:
            # A reused window already holds its content, so ordering it in is the moment it shows.
            pending.wid, pending.created, pending.ordered = int(match[1]), stamp, stamp
            pending.rect = shown[pending.wid]
            if pending.rect and pending.rect[2] * pending.rect[3] > 4:
                pending.visible = stamp
            current, pending = pending, None
            menus.append(current)
        elif current and (match := ORDERED.search(line)) and int(match[1]) == current.wid:
            if match[2] == "1" and current.ordered is None:
                current.ordered = stamp
            elif match[2] == "0":
                current = None
        elif current and (match := RELEASED.search(line)) and int(match[1]) == current.wid:
            current = None
        elif current and (match := FLUSHED.search(line)) and int(match[1]) == current.wid:
            left, top, width, height = (int(match[n]) for n in range(2, 6))
            current.rect = (left, top, width, height)
            shown[current.wid] = current.rect
            if width * height > 4:
                if current.visible is None:
                    current.visible = stamp
                current.flushes.append(stamp)
    if pending:
        menus.append(pending)
    return [menu for menu in menus if menu.line >= first_line]


TITLED = re.compile(r'window titled pid=\d+ wid=(\d+) title="([^"]*)"')


def read_rapid(lines):
    """Menu bar clicks made one after another, and the menus that showed.

    Returns the click times, the (time, wid) of each menu that showed and the title of each window.
    A menu shows when its window gets its first real frame, or, for a window AppKit keeps and
    orders in again, when it is ordered in. Menus may skip clicks that a newer click replaced, so
    the question is when the last one lands, not whether each click got its own."""
    clicks, shows, titles = [], [], {}
    pointer = (0, 0)
    known, unseen = set(), set()
    for raw in lines:
        line = ANSI.sub("", raw)
        stamp = seconds(line)
        if stamp is None:
            continue
        if match := POINTER.search(line):
            pointer = (int(match[1]), int(match[2]))
        elif match := BUTTON.search(line):
            if int(match[1]) == BTN_LEFT and match[2] == "true" and pointer[1] < MENU_BAR_HEIGHT:
                clicks.append(stamp)
        elif match := CREATED.search(line):
            if clicks:
                unseen.add(int(match[2]))
        elif match := TITLED.search(line):
            titles[int(match[1])] = match[2]
        elif match := ORDERED.search(line):
            if match[2] == "1" and int(match[1]) in known:
                shows.append((stamp, int(match[1])))
        elif match := FLUSHED.search(line):
            wid = int(match[1])
            if int(match[4]) * int(match[5]) > 4 and wid in unseen:
                unseen.discard(wid)
                known.add(wid)
                shows.append((stamp, wid))
    return clicks, shows, titles


def read_bar_sweep(lines, first_line=0):
    """A menu open while the pointer moves along the menu bar, which should open each title's menu.

    Returns the pointer samples in the bar as (time, x), the menus that showed as (time, wid), the
    title of each window and the left edge of each menu window, which is its title's left edge."""
    samples, shows, titles, lefts = [], [], {}, {}
    pointer = (0, 0)
    known, unseen = set(), set()
    for number, raw in enumerate(lines):
        line = ANSI.sub("", raw)
        stamp = seconds(line)
        if stamp is None:
            continue
        if match := POINTER.search(line):
            pointer = (int(match[1]), int(match[2]))
            if pointer[1] < MENU_BAR_HEIGHT and number >= first_line:
                samples.append((stamp, pointer[0]))
        elif match := CREATED.search(line):
            unseen.add(int(match[2]))
        elif match := TITLED.search(line):
            titles[int(match[1])] = match[2]
        elif match := ORDERED.search(line):
            if match[2] == "1" and int(match[1]) in known and number >= first_line:
                shows.append((stamp, int(match[1])))
        elif match := FLUSHED.search(line):
            wid = int(match[1])
            if int(match[4]) * int(match[5]) > 4:
                lefts[wid] = int(match[2])
                if wid in unseen:
                    unseen.discard(wid)
                    known.add(wid)
                    if number >= first_line:
                        shows.append((stamp, wid))
    return samples, shows, titles, lefts


def read_skylight(lines):
    queued, scan = [], []
    for raw in lines:
        if match := OPENING.search(ANSI.sub("", raw)):
            queued.append(int(match[1]) / 1000)
            scan.append(int(match[2]) / 1000)
    return queued, scan


def describe(name, values):
    return (
        f"{name} n={len(values)} p50={percentile(values, 0.5):.0f}ms "
        f"p90={percentile(values, 0.9):.0f}ms max={max(values):.0f}ms"
    )


def main_bar_sweep(args):
    samples, shows, titles, lefts = read_bar_sweep(Path(args.wayland_log).read_text(errors="replace").splitlines(), args.first_line)
    failures, lags, seen = [], [], []
    # Crossing into a title's span is the first pointer sample at or past its left edge, after the
    # first menu showed, which is the click that started the run.
    start = shows[0][0] if shows else None
    for stamp, wid in shows[1:]:
        title = titles.get(wid, "?")
        left = lefts.get(wid)
        if left is None or title in seen:
            continue
        crossed = next((t for t, x in samples if t >= start and x >= left), None)
        if crossed is None:
            continue
        seen.append(title)
        lag = max(stamp - crossed, 0) * 1000
        lags.append(lag)
        print(f"SWEEP {title!r} (left edge {left}) opened {lag:.0f}ms after the pointer reached it")
    if len(seen) < args.expect_titles:
        failures.append(f"the sweep opened {len(seen)} other menus ({', '.join(seen) or 'none'}), expected {args.expect_titles}")
    if lags:
        print(f"SUMMARY {describe('bar-sweep', lags)} budget={args.open_budget_ms:.0f}ms")
        if max(lags) > args.open_budget_ms:
            failures.append(f"a menu opened {max(lags):.0f}ms after the pointer reached its title, over {args.open_budget_ms:.0f}ms")
    for failure in failures:
        print(f"FAIL {failure}")
    print("MENU_PERF " + ("FAIL" if failures else "PASS"))
    return 1 if failures else 0


def main_rapid(args):
    clicks, shows, titles = read_rapid(Path(args.wayland_log).read_text(errors="replace").splitlines())
    failures = []
    print(f"CLICKS {len(clicks)} MENUS {len(shows)}")
    for stamp, wid in shows:
        after = (stamp - clicks[0]) * 1000 if clicks else 0
        print(f"SHOW wid={wid} title={titles.get(wid, '?')!r} at +{after:.0f}ms from the first click")
    if args.skylight_log:
        queued, _scan = read_skylight(Path(args.skylight_log).read_text(errors="replace").splitlines())
        if queued:
            print(f"SKYLIGHT {describe('click-to-main-thread', queued)}")
    if len(clicks) < args.expect_opens:
        failures.append(f"measured {len(clicks)} clicks, expected {args.expect_opens}")
    if not shows:
        failures.append("no click was answered with a menu")
    elif clicks:
        # How long the last menu trailed the last click: the backlog a user is still waiting on.
        backlog = max(shows[-1][0] - clicks[-1], 0) * 1000
        last = titles.get(shows[-1][1], "?")
        print(f"BACKLOG last menu ({last!r}) {backlog:.0f}ms after the last click, budget={args.open_budget_ms:.0f}ms")
        if backlog > args.open_budget_ms:
            failures.append(f"the last menu came {backlog:.0f}ms after the last click, over {args.open_budget_ms:.0f}ms")
        # Catching up on older clicks: a menu other than the last title's showing after the last click.
        # A menu already opening when the last click arrives cannot be called back, so it may still
        # show for a moment; anything later than that is an old click being served.
        stale = [
            titles.get(wid, "?")
            for stamp, wid in shows
            if stamp > clicks[-1] + IN_FLIGHT_S and titles.get(wid, "?") != last
        ]
        if stale:
            failures.append(f"old menus popped up after the last click: {', '.join(stale)}")
        if args.expect_last_title and last != args.expect_last_title:
            failures.append(f"the last menu was {last!r}, expected {args.expect_last_title!r}")
    for failure in failures:
        print(f"FAIL {failure}")
    print("MENU_PERF " + ("FAIL" if failures else "PASS"))
    return 1 if failures else 0


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("wayland_log")
    parser.add_argument("skylight_log", nargs="?")
    parser.add_argument("--open-budget-ms", type=float, default=500)
    parser.add_argument("--gap-budget-ms", type=float, default=400)
    parser.add_argument("--expect-opens", type=int, default=1)
    parser.add_argument("--expect-sweeps", type=int, default=0)
    parser.add_argument("--expect-last-title", help="with --rapid, the title of the menu that must show last")
    parser.add_argument("--first-line", type=int, default=0, help="only judge menus clicked from this line (from 0)")
    parser.add_argument("--bar-sweep", action="store_true", help="judge a pointer sweep along the menu bar with a menu open")
    parser.add_argument("--expect-titles", type=int, default=5, help="with --bar-sweep, other menus that must open")
    parser.add_argument("--rapid", action="store_true", help="judge rapid-fire clicks instead of single opens")
    args = parser.parse_args(argv)

    if args.bar_sweep:
        return main_bar_sweep(args)
    if args.rapid:
        return main_rapid(args)
    menus = read_menus(Path(args.wayland_log).read_text(errors="replace").splitlines(), args.first_line)
    failures, opens, gaps, sweeps = [], [], [], 0
    for number, menu in enumerate(menus, 1):
        point = f"{menu.point[0]},{menu.point[1]}"
        if menu.visible is None:
            print(f"OPEN #{number} click={point} NEVER SHOWED")
            failures.append(f"menu #{number} at {point} never showed content")
            continue
        opens.append(menu.open_ms())
        print(
            f"OPEN #{number} click={point} wid={menu.wid} "
            f"{'created' if menu.created != menu.ordered else 'reused'}="
            f"{(menu.created - menu.clicked) * 1000:.0f}ms "
            f"ordered={((menu.ordered or menu.visible) - menu.clicked) * 1000:.0f}ms "
            f"visible={menu.open_ms():.0f}ms"
        )
        if (found := menu.gaps_ms()) is not None:
            sweeps += 1
            gaps += found
            print(
                f"HOVER #{number} wid={menu.wid} moves={len(menu.sweep())} "
                f"flushes={len(found) - 1} {describe('gap', found)}"
            )
    if args.skylight_log:
        queued, scan = read_skylight(Path(args.skylight_log).read_text(errors="replace").splitlines())
        if queued:
            print(f"SKYLIGHT {describe('click-to-main-thread', queued)}")
            print(f"SKYLIGHT {describe('find-title', scan)}")
    if len(opens) < args.expect_opens:
        failures.append(f"measured {len(opens)} menu opens, expected {args.expect_opens}")
    if opens:
        print(f"SUMMARY {describe('open', opens)} budget={args.open_budget_ms:.0f}ms")
        if percentile(opens, 0.9) > args.open_budget_ms:
            failures.append(f"open p90 {percentile(opens, 0.9):.0f}ms is over {args.open_budget_ms:.0f}ms")
    if sweeps < args.expect_sweeps:
        failures.append(f"measured {sweeps} hover sweeps, expected {args.expect_sweeps}")
    if gaps:
        print(f"SUMMARY {describe('hover-gap', gaps)} budget={args.gap_budget_ms:.0f}ms")
        if percentile(gaps, 0.9) > args.gap_budget_ms:
            failures.append(f"hover gap p90 {percentile(gaps, 0.9):.0f}ms is over {args.gap_budget_ms:.0f}ms")
    for failure in failures:
        print(f"FAIL {failure}")
    print("MENU_PERF " + ("FAIL" if failures else "PASS"))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
