#!/usr/bin/env python3
"""Write one client's recorded MIG requests in the relay's forwarded form, for the replay tests of windowserver-base.

Usage: mig-fixture.py RECORDING --app NAME --routines A,B,... [--limit N] > fixture.txt

RECORDING is a `ws-dtrace.txt` of ws-mig.d. The client is the one whose `CreateApplication` carries NAME. Each output
line is `<msgh_id> <request hex> <reply hex>`: the request as the relay forwards it (header ports cleared, each
out-of-line descriptor's address replaced by its offset in the blob, the blob appended) and the reply message
WindowServer built (empty if the recording has none). Requests of routines not in --routines are left out, and so are
requests the recording cut short (nothing is padded); the leading `#` lines say which.
"""
import argparse
import collections
import importlib.util
import struct
import sys
from pathlib import Path

spec = importlib.util.spec_from_file_location("ms", Path(__file__).with_name("mig-samples.py"))
ms = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ms)


def forwarded(call):
    """The request in the relay's forwarded form, or None if the recording cut it short.

    Nothing is padded: a message the dump keeps only 1024 bytes of, or an out-of-line region it keeps only 4096 bytes of
    (and the one saved region must be the descriptor's whole size), is not a recorded request, so it is not written.
    `index` of an `ool` record is the position among all descriptors, ports included.
    """
    data = bytearray(call.request.data)
    bits = struct.unpack_from("<I", data, 0)[0]
    if len(data) < 24 or len(data) != int(call.request.fields["size"]):
        return None
    struct.pack_into("<III", data, 8, 0, 0, 0)  # remote, local
    struct.pack_into("<I", data, 16, 0)  # voucher
    # The kernel's bits carry the reply port's disposition; the relay's forwarded form keeps only the complex flag.
    struct.pack_into("<I", data, 0, bits & 0x80000000)
    blob = bytearray()
    if bits & 0x80000000:
        count = struct.unpack_from("<I", data, 24)[0]
        at = 28
        for index in range(count):
            if at + 12 > len(data):
                return None
            if data[at + 11] == 0:  # a port descriptor
                at += 12
                continue
            if at + 16 > len(data):
                return None
            size = struct.unpack_from("<I", data, at + 12)[0]
            payload = call.ool.get(index, b"")
            if len(payload) != size:
                return None
            struct.pack_into("<Q", data, at, len(blob))
            blob += payload
            at += 16
    return bytes(data) + bytes(blob)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("recording", type=Path)
    ap.add_argument("--app", required=True)
    ap.add_argument("--routines", required=True)
    ap.add_argument("--limit", type=int, default=400)
    args = ap.parse_args()
    wanted = set(args.routines.split(","))
    calls = ms.calls(ms.parse(args.recording.read_text(errors="replace")))
    local = next(c.local for c in calls if c.name == "CreateApplication" and args.app.encode() in bytes(c.request.data))
    out, left_out = 0, collections.Counter()
    lines = []
    for call in calls:
        if call.local != local or call.name not in wanted:
            continue
        request = forwarded(call)
        if request is None:
            left_out[call.name] += 1
            continue
        # A reply the dump cut short is not a recorded reply either.
        whole = call.reply is not None and len(call.reply.data) == int(call.reply.fields["size"])
        reply = bytes(call.reply.data).hex() if whole else ""
        lines.append("%d %s %s" % (call.msgh_id, request.hex(), reply))
        out += 1
        if out >= args.limit:
            break
    print("# Recorded bytes only (written by harness/macos-probe/mig-fixture.py from %s): `<msgh_id> <request> <reply>`," % args.recording.parent.name)
    print("# the request in the relay's forwarded form, the reply as WindowServer built it. Requests the recording cut short")
    print("# are left out: " + (", ".join("%s x%d" % item for item in sorted(left_out.items())) or "none") + ".")
    print("\n".join(lines))
    print("%d requests of %s on port %s, %d left out as truncated" % (out, args.app, local, sum(left_out.values())), file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
