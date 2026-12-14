#!/usr/bin/env python3
"""Offline tests for the pure logic in sugarplum-vm-input.py (no /dev/uinput needed)."""
import importlib.util
import pathlib
import sys

sys.dont_write_bytecode = True
path = pathlib.Path(__file__).with_name("sugarplum-vm-input.py")
spec = importlib.util.spec_from_file_location("aqua_vm_input", path)
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)


def raises(fn, *args):
    try:
        fn(*args)
    except ValueError:
        return True
    return False


assert m.parse_point("702,528") == ((702, 528), None)
assert m.parse_point("702,528,784,596") == ((702, 528), (784, 596))
assert m.parse_point("-3,4") == ((-3, 4), None)
for bad in ("1", "1,2,3", "a,b", "1,2,3,x", ""):
    assert raises(m.parse_point, bad), bad
assert m.parse_key_codes(["3", "-3", "126", "-126"]) == [3, -3, 126, -126]
for bad in ("0", "127", "-127", "x", "1.5"):
    assert raises(m.parse_key_codes, [bad]), bad
assert m.parse_fractions("0.5,1") == (0.5, 1.0)
for bad in ("0.5", "2,0", "a,b", "-0.1,0"):
    assert raises(m.parse_fractions, bad), bad
assert m.last_position("pointer at 1,2\nx\npointer at -5,300 z") == (-5, 300)
assert m.last_position("nothing") is None

a1, a2 = round(0.4 * 65535), round(0.6 * 65535)
cal = m.calibrate((a1, a1), (1367, 803), (a2, a2), (2051, 1232))
for target in ((1367, 803), (2051, 1232), (1709, 1017), (702, 528), (0, 0)):
    ax, ay = m.abs_for(cal, *target)
    px = cal[0][0] * ax + cal[0][1]
    py = cal[1][0] * ay + cal[1][1]
    assert abs(px - target[0]) <= 1 and abs(py - target[1]) <= 1, (target, px, py)
assert abs(m.abs_for(cal, 1709, 1017)[0] - 32768) <= 2
assert m.abs_for(cal, 100000, -100000) == (65535, 0)
assert m.abs_for(cal, 702, 528, (10, -10)) != m.abs_for(cal, 702, 528)
assert raises(m.calibrate, (a1, a1), (100, 100), (a2, a2), (120, 400))
assert raises(m.calibrate, (a1, a1), (100, 100), (a2, a2), (400, 120))
assert raises(m.calibrate, (a1, a1), (100, 100), (a1, a2), (400, 400))
assert m.within((10, 10), (11, 9)) and not m.within((10, 10), (12, 10)) and not m.within(None, (0, 0))
a = m.parse_args(["keys", "125", "-125"])
assert a.codes == [125, -125] and a.deadline == 8.0
a = m.parse_args(["keys", "--deadline", "3", "-3", "3"])
assert a.codes == [-3, 3] and a.deadline == 3.0
a = m.parse_args(["keys", "--pointer-log", "/tmp/log", "54", "500,185", "-54"])
assert a.codes == [54, "500,185", -54] and a.pointer_log == "/tmp/log"
a = m.parse_args(["mouse", "--deadline", "3", "/tmp/log", "1,2"])
assert a.deadline == 3.0 and a.points == [((1, 2), None)] and a.log == "/tmp/log"
print("python input tests passed")
sys.exit(0)
