#!/usr/bin/env python3
"""Write one client's recorded MIG requests in the relay's forwarded form, for the replay tests of windowserver-mach.

Usage: mig-fixture.py RECORDING --app NAME --routines A,B,... [--limit N] > fixture.txt
       mig-fixture.py RECORDING --ports PORT,PORT,... --routines A,B,... [--limit N] > fixture.txt
       mig-fixture.py --self-test

RECORDING is a `ws-dtrace.txt` of ws-mig.d. The client is the one whose `CreateApplication` carries NAME. Each output
line is `<msgh_id> <request hex> <reply hex>`: the request as the relay forwards it (header ports cleared, each
out-of-line descriptor's address replaced by its offset in the blob, the blob appended) and the reply message
WindowServer built (empty if the recording has none). Requests of routines not in --routines are left out, and so are
requests the recording cut short (nothing is padded); the leading `#` lines say which.

An app with several connections, or one that starts more than once in a recording, is named by its connection ports instead (the
`local` fields of its `req` records). Each line then ends with a fourth field, the position of the request's port in PORTS.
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


def port_of_app(all_calls, app):
    """The port of the client whose `CreateApplication` carries `app`."""
    return next(c.local for c in all_calls if c.name == "CreateApplication" and app.encode() in bytes(c.request.data))


def fixture_lines(all_calls, ports, wanted, limit):
    """The fixture lines for the calls on `ports`, and the left-out routine names (a Counter).

    With more than one port, each line ends with the position of its own.
    """
    left_out = collections.Counter()
    lines = []
    for call in all_calls:
        if call.local not in ports or call.name not in wanted:
            continue
        request = forwarded(call)
        if request is None:
            left_out[call.name] += 1
            continue
        # A reply the dump cut short is not a recorded reply either.
        whole = call.reply is not None and len(call.reply.data) == int(call.reply.fields["size"])
        reply = bytes(call.reply.data).hex() if whole else ""
        line = "%d %s %s" % (call.msgh_id, request.hex(), reply)
        lines.append("%s %d" % (line, ports.index(call.local)) if len(ports) > 1 else line)
        if len(lines) >= limit:
            break
    return lines, left_out


def dump(header, data):
    """One record of a ws-mig.d recording: the header line and the bytes as `offset: xx xx ...` rows."""
    rows = ["%s\n" % header]
    for at in range(0, len(data), 16):
        rows.append("%9x: %s" % (at, " ".join("%02x" % b for b in data[at:at + 16])))
    return "\n".join(rows) + "\n\n"


def self_test():
    def message(bits, msgh_id, body, local=0xaa):
        # bits, size, remote port, local port, voucher, id, then the body
        return struct.pack("<IIIIII", bits, 24 + len(body), 0x100, local, 0x55, msgh_id) + body

    simple = message(0x1112, 7000, b"\x01\x02\x03\x04")
    # A complex request: one descriptor count, a port descriptor (type byte 0), then an out-of-line descriptor (type byte 1)
    # whose address is the process's own and whose size is 8; the recording saves its 8 bytes as `ool index=1`.
    port_descriptor = struct.pack("<IIBBBB", 0x2103, 0, 0, 0, 0, 0)[:8] + bytes([0, 0, 20, 0])
    ool_descriptor = struct.pack("<Q", 0x7f0000001000) + struct.pack("<I", 8)[:3] + bytes([1]) + struct.pack("<I", 8)
    complex_request = message(0x80001112, 7001, struct.pack("<I", 2) + port_descriptor + ool_descriptor)
    # A request the dump cut short: its size field says more bytes than the records hold.
    cut = message(0x1112, 7002, b"\x09" * 8)
    app = message(0x1112, 7003, b"TestApp\x00")
    text = "".join([
        dump("1 req _XCreateApplication tid=1 id=7003 size=%d bits=0x1112 remote=0x100 local=0xaa" % len(app), app),
        dump("1 req _XPlain tid=1 id=7000 size=%d bits=0x1112 remote=0x100 local=0xaa" % len(simple), simple),
        dump("1 rep _XPlain tid=1 id=7100 size=28 bits=0x12 retcode=0", message(0x12, 7100, b"\x00" * 4)),
        dump("1 req _XComplex tid=1 id=7001 size=%d bits=0x80001112 remote=0x100 local=0xaa" % len(complex_request), complex_request),
        dump("1 ool _XComplex tid=1 index=1 size=8", bytes(range(8))),
        dump("1 req _XCut tid=1 id=7002 size=%d bits=0x1112 remote=0x100 local=0xaa" % (len(cut) + 16), cut),
        # Another client's request is not this client's.
        dump("2 req _XPlain tid=2 id=7000 size=%d bits=0x1112 remote=0x100 local=0xbb" % len(simple), simple),
    ])
    calls = list(ms.calls(ms.parse(text)))
    local = port_of_app(calls, "TestApp")
    assert local == "0xaa", local
    lines, left_out = fixture_lines(calls, [local], {"Plain", "Complex", "Cut"}, 400)
    assert dict(left_out) == {"Cut": 1}, left_out
    assert len(lines) == 2, lines
    # The plain request: remote, local and voucher cleared, bits reduced to the complex flag (0), nothing appended.
    want_plain = struct.pack("<IIIIII", 0, len(simple), 0, 0, 0, 7000) + b"\x01\x02\x03\x04"
    assert lines[0] == "7000 %s %s" % (want_plain.hex(), message(0x12, 7100, b"\x00" * 4).hex()), lines[0]
    # The complex one: the out-of-line descriptor's address becomes its offset (0) in the blob that follows; no reply.
    cleared = struct.pack("<IIIIII", 0x80000000, len(complex_request), 0, 0, 0, 7001)
    want_ool = struct.pack("<Q", 0) + struct.pack("<I", 8)[:3] + bytes([1]) + struct.pack("<I", 8)
    want_complex = cleared + struct.pack("<I", 2) + port_descriptor + want_ool + bytes(range(8))
    assert lines[1] == "7001 %s " % want_complex.hex(), lines[1]
    # A limit stops the output.
    assert len(fixture_lines(calls, [local], {"Plain", "Complex"}, 1)[0]) == 1
    # Two ports: both clients' requests in the recording's order, each with the position of its port.
    both, _ = fixture_lines(calls, ["0xbb", "0xaa"], {"Plain"}, 400)
    assert [line.rsplit(" ", 1)[1] for line in both] == ["1", "0"], both
    assert both[1] == "7000 %s  0" % want_plain.hex(), both
    print("self-test ok", file=sys.stderr)
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("recording", type=Path, nargs="?")
    ap.add_argument("--app")
    ap.add_argument("--ports", help="connection ports as the recording writes them, such as 0x1f11b,0x1eb1b")
    ap.add_argument("--routines")
    ap.add_argument("--limit", type=int, default=400)
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()
    if args.self_test:
        return self_test()
    if not (args.recording and args.routines and bool(args.app) != bool(args.ports)):
        ap.error("give RECORDING, --routines and one of --app and --ports")
    wanted = set(args.routines.split(","))
    calls = list(ms.calls(ms.parse(args.recording.read_text(errors="replace"))))
    ports = args.ports.split(",") if args.ports else [port_of_app(calls, args.app)]
    lines, left_out = fixture_lines(calls, ports, wanted, args.limit)
    print("# Recorded bytes only (written by harness/macos-probe/mig-fixture.py from %s): `<msgh_id> <request> <reply>`," % args.recording.parent.name)
    print("# the request in the relay's forwarded form, the reply as WindowServer built it. Requests the recording cut short")
    print("# are left out: " + (", ".join("%s x%d" % item for item in sorted(left_out.items())) or "none") + ".")
    if len(ports) > 1:
        print("# The last field is the connection: the position of its port in %s." % ", ".join(ports))
    print("\n".join(lines))
    print("%d requests of %s on %s, %d left out as truncated" % (len(lines), args.app or "one app", ", ".join(ports), sum(left_out.values())), file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
