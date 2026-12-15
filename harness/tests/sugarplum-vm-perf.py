#!/usr/bin/env python3
"""Frame rate and per-stage times from the log slices of one Dock sweep.

sugarplum-vm-perf.py SECONDS WAYLAND_SLICE SKYLIGHT_SLICE

Frames are the compositor's "window flushed" lines per window. Stage times come
from the "frame timing" (SkyLight), "texture upload" and "composed frame"
(compositor) debug events, so both components must log at debug.
"""

import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

ANSI = re.compile(r"\x1b\[[0-9;]*m")
FIELD = re.compile(r"(\w+)=(\S+)")
EVENTS = ("frame timing", "texture upload", "composed frame", "surface observer pass")


def summarize(seconds, lines):
    frames = Counter()
    stages = defaultdict(list)
    for line in map(lambda text: ANSI.sub("", text), lines):
        fields = dict(FIELD.findall(line))
        if "window flushed" in line:
            frames[fields.get("pid"), fields.get("wid"), fields.get("size")] += 1
            continue
        event = next((name for name in EVENTS if name in line), None)
        if event is None:
            continue
        size = f"{fields['width']}x{fields['height']}" if "width" in fields else ""
        for key, value in fields.items():
            if key.endswith("_us") and value.isdigit():
                stages[event, size, key].append(int(value))
    out = [f"sweep_seconds={seconds:g}"]
    for (pid, wid, size), count in frames.most_common():
        out.append(f"FPS pid={pid} wid={wid} size={size} frames={count} fps={count / seconds:.1f}")
    for (event, size, key), values in sorted(stages.items()):
        values.sort()
        p50, p90 = values[len(values) // 2], values[len(values) * 9 // 10]
        out.append(f"STAGE {event!r} {size} {key} n={len(values)} p50={p50 / 1000:.1f}ms p90={p90 / 1000:.1f}ms")
    return out


def main(argv):
    seconds, *paths = argv
    lines = [line for path in paths for line in Path(path).read_text(errors="replace").splitlines()]
    print("\n".join(summarize(float(seconds), lines)))


if __name__ == "__main__":
    main(sys.argv[1:])
