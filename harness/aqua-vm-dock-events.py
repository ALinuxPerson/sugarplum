#!/usr/bin/env python3
"""Match Dock's Big Sur creation, ready and death callbacks to live XPC snapshots."""

import re
import sys
from collections import Counter
from datetime import datetime
from pathlib import Path


def check(run):
    start = datetime.strptime(run.name.split(".")[0], "dock-%Y%m%d-%H%M%S")
    since = start.strftime("%Y-%m-%d %H:%M:%S")
    dock = (run / "baseline.list").read_text().split()[2]
    expected = set()
    for snapshot in [run / "textedit.list", *run.glob("calc-*-live.list")]:
        for line in snapshot.read_text().splitlines():
            if line.startswith("APP ") and "com.apple.dock " not in line:
                _, bundle, pid, asn = line.split()
                expected.add((bundle, int(pid), int(asn)))
    seen = Counter()
    log = run / "db-trace.log"
    if not log.exists():
        log = run.parents[1] / "prefix-apple-lsd-finder/var/log/libtrace_messages.log"
    marker = f"[Dock ({dock})]: com.apple.launchservices/cas Debug: Calling block with kLSNotifyApplication"
    with log.open(errors="replace") as stream:
        for line in stream:
            if marker not in line or line[:19] < since:
                continue
            kind = line.split(marker, 1)[1].split()[0]
            if kind not in ("Creation", "Ready", "Death"):
                continue
            bundle = re.search(r'"CFBundleIdentifier"="([^"]+)"', line)
            pid = re.search(r'"pid"=(\d+)', line)
            asn = re.search(r'"LSASN"=ASN:0x0-0x([0-9a-fA-F]+):', line)
            if not (bundle and pid and asn):
                continue
            key = (bundle[1], int(pid[1]), int(asn[1], 16))
            if key in expected:
                seen[key, kind] += 1
                print(line[:22], "Dock", dock, kind, *key)
    if not expected:
        sys.exit("No app registrations to verify")
    for key in sorted(expected):
        for kind in ("Creation", "Ready", "Death"):
            if seen[key, kind] != 1:
                sys.exit(f"Expected one {kind} for {key}, got {seen[key, kind]}")
    print(f"Verified {len(expected)} app registrations against {sum(seen.values())} Dock callbacks")


if __name__ == "__main__":
    check(Path(sys.argv[1]).resolve())
