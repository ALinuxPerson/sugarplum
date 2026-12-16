#!/usr/bin/python3
# uinput keyboard and absolute-pointer helper for the VM test runners.
# Runs on the VM as root, stdlib only: sudo -A /usr/bin/python3 -I sugarplum-vm-input.py SUBCOMMAND ...
#
#   keys [--deadline S] [--pointer-log LOG] CODE...   evdev key codes (press positive, release negative).
#                                        With a pointer log, a POINT may appear between key events.
#   mouse [--deadline S] [--hover] LOG POINT...    POINT is X,Y (move, click) or X,Y,X2,Y2 (press, drag, release) in
#                                        compositor coordinates. LOG is the compositor log with "pointer at X,Y" lines.
#   sweep [--deadline S] [--seconds S] [--period S] [--rate HZ] LOG X,Y X,Y
#                                        move between two compositor points without pressing (frame rate runs)
#   rapid [--deadline S] [--repeats N] [--gap S] LOG X,Y...
#                                        click each point in turn, N times over, with GAP seconds between clicks and no
#                                        position check after the move (menu bar rapid-fire runs)
#   park [--deadline S] FX,FY            move the absolute pointer to screen fractions 0..1 and exit
#
# The pointer is an absolute device (0..65535 per axis) that KWin maps to the screen. Each mouse run calibrates
# abs -> compositor pixels from two samples read back from LOG, then re-verifies the position before every press.
# Status lines: "input[<subcommand>] +S.SSSs <message>". Exit codes: 0 ok, 2 usage, 3 pointer calibration or
# position failure, 4 deadline, 5 teardown timeout before delivery. Teardown is bounded (3 s) and skips
# interpreter shutdown with os._exit.
import argparse
import fcntl
import os
import re
import signal
import struct
import subprocess
import sys
import time

UI_SET_EVBIT = 0x40045564
UI_SET_KEYBIT = 0x40045565
UI_SET_ABSBIT = 0x40045567
UI_DEV_SETUP = 0x405C5503
UI_ABS_SETUP = 0x401C5504
UI_DEV_CREATE = 0x5501
UI_DEV_DESTROY = 0x5502
EV_SYN, EV_KEY, EV_ABS = 0, 1, 3
ABS_X, ABS_Y = 0, 1
BTN_LEFT, BTN_RIGHT, BTN_MIDDLE = 0x110, 0x111, 0x112
ABS_MAX = 65535
JITTER = 97
SETTLE_S = 1.0
TEARDOWN_S = 3.0
POINTER_RE = re.compile(r"pointer at (-?\d+),(-?\d+)")

START = time.monotonic()


def raise_timeout(signum, frame):
    raise TimeoutError


class HelperError(Exception):
    def __init__(self, message, code):
        super().__init__(message)
        self.code = code


def parse_key_codes(values):
    codes = []
    for value in values:
        try:
            code = int(value)
        except ValueError:
            raise ValueError(f"key code {value!r} is not an integer") from None
        if code == 0 or not 1 <= abs(code) <= 126:
            raise ValueError(f"key code {value!r} must be nonzero with absolute value 1..126")
        codes.append(code)
    return codes


def parse_point(text):
    parts = text.split(",")
    if len(parts) not in (2, 4):
        raise ValueError(f"point {text!r} must be X,Y or X,Y,X2,Y2")
    try:
        numbers = tuple(int(part) for part in parts)
    except ValueError:
        raise ValueError(f"point {text!r} has a non-integer coordinate") from None
    return numbers[:2], (numbers[2:] or None)


def parse_fractions(text):
    parts = text.split(",")
    if len(parts) != 2:
        raise ValueError(f"fractions {text!r} must be FX,FY")
    try:
        fx, fy = float(parts[0]), float(parts[1])
    except ValueError:
        raise ValueError(f"fractions {text!r} are not numbers") from None
    if not (0.0 <= fx <= 1.0 and 0.0 <= fy <= 1.0):
        raise ValueError(f"fractions {text!r} must be within 0..1")
    return fx, fy


def last_position(text):
    matches = POINTER_RE.findall(text)
    return (int(matches[-1][0]), int(matches[-1][1])) if matches else None


def calibrate(abs1, pos1, abs2, pos2):
    """Per-axis (slope, offset) with pixel = slope * abs + offset. Raises ValueError on a degenerate sample."""
    axes = []
    for axis in (0, 1):
        span = pos2[axis] - pos1[axis]
        if abs(span) <= 50 or abs2[axis] == abs1[axis]:
            raise ValueError(f"axis {'xy'[axis]} span {span} px is too small to calibrate")
        slope = span / (abs2[axis] - abs1[axis])
        axes.append((slope, pos1[axis] - slope * abs1[axis]))
    return tuple(axes)


def clamp_abs(value):
    return max(0, min(ABS_MAX, round(value)))


def abs_for(cal, x, y, bias=(0, 0)):
    """Absolute device value for a compositor pixel, plus an optional correction in abs units."""
    return (
        clamp_abs((x - cal[0][1]) / cal[0][0] + bias[0]),
        clamp_abs((y - cal[1][1]) / cal[1][0] + bias[1]),
    )


def within(pos, target, tolerance=1):
    return pos is not None and abs(pos[0] - target[0]) <= tolerance and abs(pos[1] - target[1]) <= tolerance


def status(command, message):
    print(f"input[{command}] +{time.monotonic() - START:.3f}s {message}", flush=True)


class Device:
    def __init__(self, command, deadline):
        self.command = command
        self.limit = START + deadline
        self.fd = os.open("/dev/uinput", os.O_WRONLY)
        self.pressed_keys = set()

    def ioctl(self, request, arg=0):
        fcntl.ioctl(self.fd, request, arg)

    def setup(self, name, product):
        self.ioctl(UI_DEV_SETUP, struct.pack("HHHH80sI", 3, 1, product, 1, name, 0))

    def create(self):
        self.ioctl(UI_DEV_CREATE)

    def emit(self, event_type, code, value):
        os.write(self.fd, struct.pack("llHHi", 0, 0, event_type, code, value))

    def sync(self):
        self.emit(EV_SYN, 0, 0)

    def check_deadline(self):
        if time.monotonic() > self.limit:
            raise HelperError("deadline exceeded", 4)

    def release_keys(self):
        for code in sorted(self.pressed_keys):
            try:
                self.emit(EV_KEY, code, 0)
                self.sync()
            except OSError:
                pass
        self.pressed_keys.clear()

    def teardown(self, delivered, final_status):
        time.sleep(0.15)
        began = time.monotonic()
        signal.signal(signal.SIGALRM, raise_timeout)
        signal.setitimer(signal.ITIMER_REAL, TEARDOWN_S)
        try:
            self.ioctl(UI_DEV_DESTROY)
            os.close(self.fd)
        except TimeoutError:
            status(self.command, f"teardown exceeded {TEARDOWN_S:.1f}s")
            os._exit(0 if delivered else 5)
        except OSError as error:
            status(self.command, f"teardown error: {error}")
        signal.setitimer(signal.ITIMER_REAL, 0)
        status(self.command, f"teardown done in {time.monotonic() - began:.3f}s")
        os._exit(final_status)


class LogTail:
    def __init__(self, path):
        self.file = open(path)
        self.file.seek(0, os.SEEK_END)
        self.latest = None

    def drain(self):
        position = last_position(self.file.read())
        if position:
            self.latest = position
        return self.latest

    def fresh(self):
        """Position from text logged since the last read, or None."""
        position = last_position(self.file.read())
        if position:
            self.latest = position
        return position

    def wait(self, timeout):
        """Newly logged position within timeout seconds, or None."""
        end = time.monotonic() + timeout
        while True:
            position = last_position(self.file.read())
            if position:
                self.latest = position
                return position
            if time.monotonic() >= end:
                return None
            time.sleep(0.02)


class Pointer:
    def __init__(self, device, tail):
        self.device, self.tail, self.cal = device, tail, None

    def move_abs(self, ax, ay):
        self.device.emit(EV_ABS, ABS_X, ax)
        self.device.emit(EV_ABS, ABS_Y, ay)
        self.device.sync()

    def goto(self, ax, ay):
        self.device.check_deadline()
        self.tail.drain()
        self.move_abs(ax, ay)
        position = self.tail.wait(0.4)
        if position is None:
            # The kernel drops an unchanged ABS value and the compositor logs nothing without motion.
            self.move_abs(min(ax + JITTER, ABS_MAX), min(ay + JITTER, ABS_MAX))
            self.move_abs(ax, ay)
            position = self.tail.wait(0.4)
        return position

    def calibrate(self):
        samples = []
        for fraction in (0.40, 0.60):
            ax = ay = round(fraction * ABS_MAX)
            position = self.goto(ax, ay)
            if position is None:
                raise HelperError(self.unreachable(), 3)
            samples.append(((ax, ay), position))
        try:
            self.cal = calibrate(samples[0][0], samples[0][1], samples[1][0], samples[1][1])
        except ValueError as error:
            raise HelperError(f"{self.unreachable()} ({error})", 3) from None
        status("mouse", f"calibration x={self.cal[0][0]:.5f}*abs{self.cal[0][1]:+.1f} "
                        f"y={self.cal[1][0]:.5f}*abs{self.cal[1][1]:+.1f} samples={samples}")

    @staticmethod
    def unreachable():
        return ("pointer did not reach the test compositor; its window must be maximized "
                "so the absolute pointer maps onto it")

    def settle(self, x, y):
        """Land within 1 px of (x, y) in at most 3 moves. Each move is a goto and only a position
        logged after it counts: outside motion off the surface logs nothing, so a stale one is never trusted."""
        bias = [0, 0]
        position = None
        for _ in range(3):
            ax, ay = abs_for(self.cal, x, y, bias)
            position = self.goto(ax, ay)
            fresh = self.tail.fresh()
            position = fresh or position
            if within(position, (x, y)):
                return position
            if position is not None:
                bias[0] += round((x - position[0]) / self.cal[0][0])
                bias[1] += round((y - position[1]) / self.cal[1][0])
        raise HelperError(f"pointer at {position}, expected {(x, y)}", 3)

    def drag_to(self, start, end):
        for step in range(1, 13):
            x = start[0] + (end[0] - start[0]) * step / 12
            y = start[1] + (end[1] - start[1]) * step / 12
            self.move_abs(*abs_for(self.cal, x, y))
            time.sleep(0.05)
            self.device.check_deadline()


def run_keys(device, args):
    device.ioctl(UI_SET_EVBIT, EV_KEY)
    for code in range(1, 127):
        device.ioctl(UI_SET_KEYBIT, code)
    device.setup(b"Aqua Wayland test keyboard", 1)
    device.create()
    status("keys", "device created")
    time.sleep(1)
    for action in args.codes:
        device.check_deadline()
        if isinstance(action, str):
            remaining = device.limit - time.monotonic()
            try:
                result = subprocess.run(
                    [sys.executable, "-I", __file__, "mouse", "--deadline", str(remaining),
                     args.pointer_log, action],
                    capture_output=True, text=True, timeout=remaining,
                )
            except subprocess.TimeoutExpired:
                raise HelperError("pointer action exceeded the input deadline", 4) from None
            if result.returncode:
                raise HelperError(f"pointer action failed: {result.stdout.strip()}",
                                  result.returncode)
            continue
        code = abs(action)
        device.emit(EV_KEY, code, int(action > 0))
        if action > 0:
            device.pressed_keys.add(code)
        else:
            device.pressed_keys.discard(code)
        device.sync()
        time.sleep(0.12)
    status("keys", f"delivered {len(args.codes)} input actions")


def run_mouse(device, args):
    tail = LogTail(args.log)
    device.ioctl(UI_SET_EVBIT, EV_KEY)
    device.ioctl(UI_SET_EVBIT, EV_ABS)
    for button in (BTN_LEFT, BTN_RIGHT, BTN_MIDDLE):
        device.ioctl(UI_SET_KEYBIT, button)
    for axis in (ABS_X, ABS_Y):
        device.ioctl(UI_SET_ABSBIT, axis)
        device.ioctl(UI_ABS_SETUP, struct.pack("H2xiiiiii", axis, 0, 0, ABS_MAX, 0, 0, 0))
    device.setup(b"Aqua Wayland test pointer", 2)
    device.create()
    status("mouse", "device created")
    time.sleep(SETTLE_S)
    pointer = Pointer(device, tail)
    pointer.calibrate()
    for start, end in args.points:
        device.check_deadline()
        position = pointer.settle(*start)
        if args.hover:
            time.sleep(0.6)  # Let a Dock tile redraw after pointer entry.
        print(f"Press at {position}", flush=True)
        device.emit(EV_KEY, BTN_LEFT, 1)
        device.pressed_keys.add(BTN_LEFT)
        device.sync()
        time.sleep(0.08)
        if end:
            pointer.drag_to(start, end)
            position = pointer.settle(*end)
        print(f"Release at {position}", flush=True)
        device.emit(EV_KEY, BTN_LEFT, 0)
        device.pressed_keys.discard(BTN_LEFT)
        device.sync()
        time.sleep(0.12)
    status("mouse", f"delivered {len(args.points)} pointer actions")


def run_sweep(device, args):
    """Move back and forth between two points at a fixed rate, without pressing."""
    tail = LogTail(args.log)
    device.ioctl(UI_SET_EVBIT, EV_KEY)
    device.ioctl(UI_SET_EVBIT, EV_ABS)
    for button in (BTN_LEFT, BTN_RIGHT, BTN_MIDDLE):
        device.ioctl(UI_SET_KEYBIT, button)
    for axis in (ABS_X, ABS_Y):
        device.ioctl(UI_SET_ABSBIT, axis)
        device.ioctl(UI_ABS_SETUP, struct.pack("H2xiiiiii", axis, 0, 0, ABS_MAX, 0, 0, 0))
    device.setup(b"Aqua Wayland test pointer", 2)
    device.create()
    status("sweep", "device created")
    time.sleep(SETTLE_S)
    pointer = Pointer(device, tail)
    pointer.calibrate()
    (start, _), (end, _) = args.points
    pointer.settle(*start)
    status("sweep", f"begin {time.monotonic():.3f}")
    began = time.monotonic()
    while (elapsed := time.monotonic() - began) < args.seconds:
        # A triangle wave: one crossing every `period` seconds.
        phase = (elapsed / args.period) % 2.0
        t = phase if phase <= 1.0 else 2.0 - phase
        x = start[0] + (end[0] - start[0]) * t
        y = start[1] + (end[1] - start[1]) * t
        pointer.move_abs(*abs_for(pointer.cal, x, y))
        time.sleep(1 / args.rate)
        device.check_deadline()
    status("sweep", f"delivered sweep end {time.monotonic():.3f}")


def run_rapid(device, args):
    """Click each point in turn, repeatedly, as fast as a hand could: move, press, release, short gap."""
    tail = LogTail(args.log)
    device.ioctl(UI_SET_EVBIT, EV_KEY)
    device.ioctl(UI_SET_EVBIT, EV_ABS)
    for button in (BTN_LEFT, BTN_RIGHT, BTN_MIDDLE):
        device.ioctl(UI_SET_KEYBIT, button)
    for axis in (ABS_X, ABS_Y):
        device.ioctl(UI_SET_ABSBIT, axis)
        device.ioctl(UI_ABS_SETUP, struct.pack("H2xiiiiii", axis, 0, 0, ABS_MAX, 0, 0, 0))
    device.setup(b"Aqua Wayland test pointer", 2)
    device.create()
    status("rapid", "device created")
    time.sleep(SETTLE_S)
    pointer = Pointer(device, tail)
    pointer.calibrate()
    clicks = 0
    status("rapid", f"begin {time.monotonic():.3f}")
    for _ in range(args.repeats):
        for (x, y), _end in args.points:
            device.check_deadline()
            pointer.move_abs(*abs_for(pointer.cal, x, y))
            time.sleep(0.02)
            device.emit(EV_KEY, BTN_LEFT, 1)
            device.pressed_keys.add(BTN_LEFT)
            device.sync()
            time.sleep(0.03)
            device.emit(EV_KEY, BTN_LEFT, 0)
            device.pressed_keys.discard(BTN_LEFT)
            device.sync()
            clicks += 1
            time.sleep(args.gap)
    status("rapid", f"delivered {clicks} pointer actions end {time.monotonic():.3f}")


def run_park(device, args):
    device.ioctl(UI_SET_EVBIT, EV_KEY)
    device.ioctl(UI_SET_EVBIT, EV_ABS)
    for button in (BTN_LEFT, BTN_RIGHT, BTN_MIDDLE):
        device.ioctl(UI_SET_KEYBIT, button)
    for axis in (ABS_X, ABS_Y):
        device.ioctl(UI_SET_ABSBIT, axis)
        device.ioctl(UI_ABS_SETUP, struct.pack("H2xiiiiii", axis, 0, 0, ABS_MAX, 0, 0, 0))
    device.setup(b"Aqua Wayland test pointer", 2)
    device.create()
    status("park", "device created")
    time.sleep(SETTLE_S)
    ax, ay = clamp_abs(args.fractions[0] * ABS_MAX), clamp_abs(args.fractions[1] * ABS_MAX)
    # Move off the target first so the kernel does not drop an unchanged value.
    device.emit(EV_ABS, ABS_X, min(ax + JITTER, ABS_MAX))
    device.emit(EV_ABS, ABS_Y, min(ay + JITTER, ABS_MAX))
    device.sync()
    device.emit(EV_ABS, ABS_X, ax)
    device.emit(EV_ABS, ABS_Y, ay)
    device.sync()
    status("park", f"delivered 1 pointer actions to abs=({ax}, {ay})")


def build_parser():
    parser = argparse.ArgumentParser(prog="sugarplum-vm-input.py", description="uinput keyboard and absolute-pointer helper (see the header comment)")
    sub = parser.add_subparsers(dest="command", required=True)
    keys = sub.add_parser("keys")
    keys.add_argument("--deadline", type=float, default=8.0)
    keys.add_argument("--pointer-log", metavar="LOG")
    keys.add_argument("codes", nargs="+", metavar="CODE")
    mouse = sub.add_parser("mouse")
    mouse.add_argument("--deadline", type=float, default=15.0)
    mouse.add_argument("--hover", action="store_true", help="pause over each target before pressing")
    mouse.add_argument("log", metavar="LOG")
    mouse.add_argument("points", nargs="+", metavar="POINT")
    sweep = sub.add_parser("sweep")
    sweep.add_argument("--deadline", type=float, default=30.0)
    sweep.add_argument("--seconds", type=float, default=10.0)
    sweep.add_argument("--period", type=float, default=2.0, help="seconds per crossing")
    sweep.add_argument("--rate", type=float, default=60.0, help="motion events per second")
    sweep.add_argument("log", metavar="LOG")
    sweep.add_argument("points", nargs=2, metavar="X,Y")
    rapid = sub.add_parser("rapid")
    rapid.add_argument("--deadline", type=float, default=60.0)
    rapid.add_argument("--repeats", type=int, default=1)
    rapid.add_argument("--gap", type=float, default=0.05, help="seconds between clicks")
    rapid.add_argument("log", metavar="LOG")
    rapid.add_argument("points", nargs="+", metavar="X,Y")
    park = sub.add_parser("park")
    park.add_argument("--deadline", type=float, default=5.0)
    park.add_argument("fractions", metavar="FX,FY")
    return parser


def parse_args(argv):
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        if args.command == "keys":
            if args.pointer_log:
                actions = []
                for action in args.codes:
                    if "," in action:
                        parse_point(action)
                        actions.append(action)
                    else:
                        actions.extend(parse_key_codes([action]))
                args.codes = actions
            else:
                args.codes = parse_key_codes(args.codes)
        elif args.command in ("mouse", "sweep", "rapid"):
            args.points = [parse_point(text) for text in args.points]
        else:
            args.fractions = parse_fractions(args.fractions)
    except ValueError as error:
        parser.error(str(error))
    if args.deadline <= 0:
        parser.error("--deadline must be positive")
    return args


def main(argv=None):
    args = parse_args(sys.argv[1:] if argv is None else argv)
    runner = {"keys": run_keys, "mouse": run_mouse, "sweep": run_sweep, "rapid": run_rapid, "park": run_park}[args.command]
    device = Device(args.command, args.deadline)
    delivered, result = False, 0
    try:
        runner(device, args)
        delivered = True
    except HelperError as error:
        status(args.command, f"error: {error}")
        result = error.code
    except BaseException as error:  # noqa: BLE001 - always release input and tear down
        status(args.command, f"unexpected {type(error).__name__}: {error}")
        result = 1
    device.release_keys()
    device.teardown(delivered, result)


if __name__ == "__main__":
    main()
