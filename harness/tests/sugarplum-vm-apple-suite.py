#!/usr/bin/env python3
"""Collect one Apple DRM startup suite. Keep one copy of each distinct PNG for review."""

import hashlib
import re
import sys
import tempfile
from pathlib import Path

LOGS = Path.home() / "sugarplum-work/logs"
PAIRED = ("typed", "resized", "closed", "calculator-return")


def require(ok, detail):
    if not ok:
        raise ValueError(detail)


def collect(summary):
    text = summary.read_text()
    runs = re.split(r"(?m)^CONTROL=", text)[1:]
    expected = [(mode, n) for mode, count in (
        ("calculator", 10), ("paired", 10), ("layout-de", 1)
    ) for n in range(1, count + 1)]
    require(len(runs) == len(expected) and "All input sequences completed." in text,
            "incomplete suite")
    require(not re.search("host_thermal=(serious|critical)", text),
            "thermal pressure during startup, review before acceptance")
    directories = set()
    frames = {}
    manifest = []
    for run, (mode, n) in zip(runs, expected):
        label = f"{mode} RUN={n}"
        require(run.startswith(label + "\n"), label)
        path = Path(run.splitlines()[1].removeprefix("LOGS=")).resolve()
        require(path.parent == LOGS and path.name.startswith("native-events-")
                and path not in directories, f"bad run directory {path}")
        directories.add(path)
        require(f"APPLE_LSD status=0 logs={path}\n" in run, f"failed {label}")
        layout = "de" if mode == "layout-de" else "us"
        require(f"SUGARPLUM_HARNESS_MODE={mode} "
                f"SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT={layout} SUGARPLUM_HARNESS_BACKEND=drm" in run,
                f"unexpected control settings for {label}")
        require(re.search(r"(?m)^Stock dyld mtime before=(.+) after=\1$", run)
                and re.search(r"vt: tty\d+ active session=", run), f"cleanup failure for {label}")
        apps = {"calculator": ["calculator"], "layout-de": ["textedit"]}.get(
            mode, ["textedit", "calculator"])
        ready = re.findall(r"(?m)^READY (\w+) attempt=(\d+)", run)
        require(ready == [(app, "1") for app in apps] and "FAILED " not in run,
                f"unexpected attempts in {label}")
        # The exit status of calculator says nothing about its clicks, keys and menus.
        require(re.search(r"(?m)^APPLE_SKYLIGHT_RESULT ok ", run), f"no ok APPLE_SKYLIGHT_RESULT in {label}")
        trace = (path / "apple-lsd.stderr").read_text(errors="replace")
        require("serverversion: <OS_xpc_uint64: 277872640>" in trace and
                trace.count("command: <OS_xpc_int64: 500>") == len(apps),
                f"missing Apple check-ins in {label}")
        names = {"calculator": ("apple-skylight-result", "apple-skylight-typed"), "layout-de": ("layout-de-typed",)}
        for name in names.get(mode, PAIRED):
            data = (path / f"{name}.png").read_bytes()
            require(data.startswith(b"\x89PNG\r\n\x1a\n"), f"bad {name} in {label}")
            digest = hashlib.sha256(data).hexdigest()
            filename = frames.setdefault(digest, (f"{mode}-{n}-{name}.png", data))[0]
            manifest.append(f"{digest}  {path.name}/{name}.png  {filename}")
    output = Path(tempfile.mkdtemp(prefix="apple-suite-", dir=LOGS))
    (output / "suite.log").write_text(text)
    (output / "frames.txt").write_text("\n".join(manifest) + "\n")
    for filename, data in frames.values():
        (output / filename).write_bytes(data)
    print(f"{len(runs)} controls, {len(manifest)} frames, inspect {len(frames)} unique PNGs")
    print(output)


if __name__ == "__main__":
    collect(Path(sys.argv[1]))
