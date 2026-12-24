#!/usr/bin/env python3
"""Offline tests for sugarplum-vm-menu-perf.py on synthetic compositor logs."""
import importlib.util
import pathlib
import sys
import tempfile

sys.dont_write_bytecode = True
path = pathlib.Path(__file__).with_name("sugarplum-vm-menu-perf.py")
spec = importlib.util.spec_from_file_location("menu_perf", path)
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)

BASE = "sugarplum_windowserver_base"
# The module that logs a window line, by the word after "window".
MODULE = {"created": "windows", "titled": "windows", "flushed": "frames", "ordered": "ordering", "level": "ordering"}


def stamp(t):
    return f"2026-12-15T13:35:{int(t):02d}.{int(t % 1 * 1e6):06d}Z"


def log_line(t, text):
    return f"{stamp(t)}  INFO {BASE}::operations::{MODULE[text.split()[1]]}: {text}"


def menu_log(open_delay, sweep_period):
    """One File menu click, then a 60 Hz sweep of 3 s whose popup flushes every sweep_period seconds."""
    lines = [
        f"{stamp(10.0)} DEBUG {BASE}::input: pointer at 120,12",
        f"{stamp(10.1)} DEBUG {BASE}::input: button code=272 pressed=true",
        f"{stamp(10.2)} DEBUG {BASE}::input: button code=272 pressed=false",
        log_line(10.1 + open_delay - 0.1, "window created pid=7 wid=118 pos=(0,0) size=240x320"),
        log_line(10.1 + open_delay - 0.05, "window flushed pid=7 wid=118 pos=(0,0) size=1x1 backing=2x2 stride=8 seq=1"),
        log_line(10.1 + open_delay - 0.02, "window ordered pid=7 wid=118 place=1"),
        log_line(10.1 + open_delay, "window flushed pid=7 wid=118 pos=(110,19) size=262x587 backing=524x1174 stride=2096 seq=2"),
    ]
    start = 10.1 + open_delay + 1.0
    # A calibration move before the sweep must not count as part of it.
    lines.append(f"{stamp(start - 0.5)} DEBUG {BASE}::input: pointer at 150,60")
    n = 0
    while n / 60 < 3.0:
        lines.append(f"{stamp(start + n / 60)} DEBUG {BASE}::input: pointer at 150,{60 + n % 40}")
        n += 1
    t = start
    while t < start + 3.0:
        lines.append(log_line(t, "window flushed pid=7 wid=118 pos=(110,19) size=262x587 backing=524x1174 stride=2096 seq=3"))
        t += sweep_period
    lines.append(log_line(start + 3.5, "window ordered pid=7 wid=118 place=0"))
    return lines


def run(lines, *args):
    with tempfile.TemporaryDirectory() as directory:
        log = pathlib.Path(directory, "wayland.log")
        log.write_text("\n".join(lines) + "\n")
        return m.main([str(log), *args])


fast = menu_log(open_delay=0.2, sweep_period=0.05)
menus = m.read_menus(fast)
assert len(menus) == 1
assert abs(menus[0].open_ms() - 200) < 1, menus[0].open_ms()
assert len(menus[0].sweep()) >= 170, "the calibration move belongs outside the sweep"
assert max(menus[0].gaps_ms()) < 100

assert run(fast, "--expect-sweeps", "1") == 0
# One second to open is over the default 500 ms budget.
assert run(menu_log(1.0, 0.05)) == 1
# Highlights reaching the screen once a second is over the 400 ms gap budget.
assert run(menu_log(0.2, 1.0), "--expect-sweeps", "1") == 1
# No menu at all, or fewer sweeps than the run should have made, fails.
assert run([f"{stamp(1)} DEBUG {BASE}::input: pointer at 5,5"]) == 1
assert run(fast, "--expect-sweeps", "2") == 1
# A click in the menu bar that makes no window is reported, not skipped.
never = [
    f"{stamp(1)} DEBUG {BASE}::input: pointer at 120,12",
    f"{stamp(1.1)} DEBUG {BASE}::input: button code=272 pressed=true",
    f"{stamp(30)} DEBUG {BASE}::input: pointer at 200,200",
]
assert run(never) == 1
# A press below the menu bar is not a menu click.
assert m.read_menus([
    f"{stamp(1)} DEBUG {BASE}::input: pointer at 120,300",
    f"{stamp(1.1)} DEBUG {BASE}::input: button code=272 pressed=true",
    log_line(1.2, "window created pid=7 wid=9 pos=(0,0) size=1x1"),
]) == []
# The second open of the same menu reuses its window: nothing is created, it is ordered in again.
reused = menu_log(0.2, 0.05)[:-1] + [
    log_line(14.0, "window ordered pid=7 wid=118 place=0"),
    f"{stamp(20.0)} DEBUG {BASE}::input: pointer at 120,12",
    f"{stamp(20.1)} DEBUG {BASE}::input: button code=272 pressed=true",
    log_line(20.25, "window ordered pid=7 wid=118 place=1"),
    log_line(20.4, "window ordered pid=7 wid=118 place=0"),
]
again = m.read_menus(reused)
assert len(again) == 2, len(again)
assert abs(again[1].open_ms() - 150) < 1, again[1].open_ms()
assert run(reused, "--expect-opens", "2") == 0
# Rapid clicks: the report is about when the last menu lands after the last click.
def rapid_log(menus, show_delay, last_title="Help"):
    lines = []
    for n in range(6):
        t = 10 + n * 0.1
        lines += [
            f"{stamp(t)} DEBUG {BASE}::input: pointer at {120 + n * 40},12",
            f"{stamp(t + 0.01)} DEBUG {BASE}::input: button code=272 pressed=true",
        ]
    for n in range(menus):
        wid = 110 + n
        title = last_title if n == menus - 1 else f"Menu{n}"
        # Earlier menus show during the burst; only the last one follows the last click.
        base = 10.2 + n * 0.1 if n < menus - 1 else 10.5 + show_delay
        lines += [
            log_line(base - 0.05, f"window created pid=7 wid={wid} pos=(0,0) size=240x320"),
            log_line(base - 0.04, f'window titled pid=7 wid={wid} title="{title}"'),
            log_line(base, f"window flushed pid=7 wid={wid} pos=(110,19) size=262x587 backing=1x1 stride=8 seq=2"),
        ]
    return lines


clicks, shows, titles = m.read_rapid(rapid_log(2, 0.1))
assert len(clicks) == 6 and len(shows) == 2, (len(clicks), len(shows))
assert titles[111] == "Help"
# The last menu must show within RAPID_BACKLOG_BUDGET_S (2.0 s) of the last click.
assert run(rapid_log(2, 0.1), "--rapid", "--expect-opens", "6") == 0
assert run(rapid_log(2, 2.0), "--rapid", "--expect-opens", "6") == 0
assert run(rapid_log(2, 2.05), "--rapid", "--expect-opens", "6") == 1
assert run(rapid_log(2, 0.1, "Go"), "--rapid") == 0
# Asked to, it judges the last title and the backlog.
assert run(rapid_log(2, 0.1), "--rapid", "--expect-last-title", "Help", "--backlog-budget-ms", "500") == 0
assert run(rapid_log(2, 3.0), "--rapid", "--backlog-budget-ms", "500") == 1
assert run(rapid_log(2, 0.1, "Go"), "--rapid", "--expect-last-title", "Help") == 1
# Fewer clicks than the run should have made is a broken measurement, and so is no click at all.
assert run(rapid_log(2, 0.1), "--rapid", "--expect-opens", "7") == 1
assert run([f"{stamp(1)} DEBUG {BASE}::input: pointer at 5,5"], "--rapid") == 1
# A window kept by AppKit is ordered in again instead of being created.
kept = rapid_log(1, 0.1) + [log_line(11.0, "window ordered pid=7 wid=110 place=1")]
assert len(m.read_rapid(kept)[1]) == 2
# Menus from before first_line teach the analyzer which windows AppKit kept, but are not judged.
both = menu_log(0.2, 0.05)[:-1] + [log_line(14.0, "window ordered pid=7 wid=118 place=0")]
later = [line.replace(":35:", ":36:") for line in menu_log(0.2, 0.05)[:7]]
later[3] = later[3].replace("window created", "window ordered").replace(" pos=(0,0) size=240x320", " place=1")
later = [line for line in later if "window flushed" not in line and "titled" not in line]
only = m.read_menus(both + later, first_line=len(both))
assert len(only) == 1 and only[0].visible is not None, only
# Native tracking: a menu is a window given level 101 and ordered in and out by HIToolbox itself.
def native_log():
    lines = [
        f"{stamp(10.0)} DEBUG {BASE}::input: pointer at 120,12",
        f"{stamp(10.1)} DEBUG {BASE}::input: button code=272 pressed=true",
        f"{stamp(10.15)} DEBUG {BASE}::background: background events client=1 cid=1 mask=37748990",
        log_line(10.2, "window created pid=7 wid=118 pos=(0,0) size=240x320"),
        log_line(10.21, "window ordered pid=7 wid=118 place=1"),
        log_line(10.22, "window level set pid=7 wid=118 level=101"),
        log_line(10.25, "window flushed pid=7 wid=118 pos=(110,19) size=262x587 backing=524x1174 stride=2096 seq=1"),
        log_line(11.0, "window ordered pid=7 wid=118 place=0"),
        log_line(11.24, "window ordered pid=7 wid=118 place=0"),
        f"{stamp(20.0)} DEBUG {BASE}::input: pointer at 120,12",
        f"{stamp(20.1)} DEBUG {BASE}::input: button code=272 pressed=true",
        log_line(20.13, "window ordered pid=7 wid=118 place=1"),
    ]
    return lines


native = m.read_menus(native_log())
assert len(native) == 2, len(native)
assert abs(native[0].open_ms() - 150) < 1, native[0].open_ms()
# The reopen needs no flush: the window is known as a menu by its level, and ordering it in shows it.
assert abs(native[1].open_ms() - 30) < 1, native[1].open_ms()
assert run(native_log(), "--expect-opens", "2") == 0
# Sweeping along the bar: every title's menu opens soon after the pointer reaches it.
def sweep_log(delay, titles=("File", "Edit", "View", "Go", "Window", "Help")):
    lefts = {"File": 110, "Edit": 152, "View": 196, "Go": 246, "Window": 284, "Help": 353}
    lines = [
        f"{stamp(9.9)} DEBUG {BASE}::input: pointer at 120,12",
        f"{stamp(10.0)} DEBUG {BASE}::input: button code=272 pressed=true",
    ]
    for n, title in enumerate(titles):
        wid = 110 + n
        t = 10.1 + n * 0.5
        lines += [
            log_line(t, f"window created pid=7 wid={wid} pos=(0,0) size=240x320"),
            log_line(t + 0.01, f'window titled pid=7 wid={wid} title="{title}"'),
            log_line(t + 0.05, f"window flushed pid=7 wid={wid} pos=({lefts[title]},19) size=200x300 backing=1x1 stride=8 seq=2"),
        ]
    # The pointer reaches each title 0.5 s apart, starting with Edit; the menus follow after `delay`.
    for n, title in enumerate(titles[1:], 1):
        lines.append(f"{stamp(10.1 + n * 0.5 - delay)} DEBUG {BASE}::input: pointer at {lefts[title] + 2},12")
    return sorted(lines)


_, shows, titles, lefts = m.read_bar_sweep(sweep_log(0.0))
assert len(shows) == 6 and titles[111] == "Edit" and lefts[111] == 152
assert run(sweep_log(0.05), "--bar-sweep") == 0
# Menus that trail the pointer by more than the budget fail.
assert run(sweep_log(0.05), "--bar-sweep", "--open-budget-ms", "10") == 1
# A sweep that opens only some menus fails.
assert run(sweep_log(0.05, ("File", "Edit", "View")), "--bar-sweep") == 1
print("menu perf tests passed")
