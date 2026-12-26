#!/usr/bin/env python3
"""Decode WindowServer's MIG messages from recordings of ws-mig.d, one routine at a time.

Usage:
  mig-samples.py RECORDING... --list [--port-local 0x..]
  mig-samples.py RECORDING... --routine NAME [--port-local 0x..] [--max N]
  mig-samples.py --self-test

RECORDING is a `ws-dtrace.txt` that harness/macos-probe/ws-mig.d wrote (its header documents the records: `req`,
`rep`, `ool` and `send`). `--port-local` keeps the requests that arrived on one port (WindowServer's name for it:
the session port, or a client's connection port).

--list     every routine with its call count and request sizes (and NO-REP n/m: requests without a `rep` record, which is not proof of no reply), in first-use order per port, and whether
           crates/skylight-protocol already has it typed (a `request!` or a `const ID: MessageId = MessageId(N)` in the source tree).
--routine  for one routine: the distinct request sizes, then the request and the reply as aligned 4-byte words
           across the samples, each word marked `=` if it is the same in every sample and `~` if it varies (the
           first six words are the header: bits, size, remote port, local port, voucher, id), the descriptors of
           the first sample, and the out-of-line payloads the recording saved for each request.
"""
import argparse
import collections
import re
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HEXLINE = re.compile(r"^\s+([0-9a-f]+):((?: [0-9a-f]{2})+)")
TYPED_BY_HAND = re.compile(r"^    const ID: MessageId = MessageId\((\d+)\)", re.M)
TYPED_BY_MACRO = re.compile(r"^request! \{\n(?: +(?:///|#\[).*\n)*    \w+ = (\d+)", re.M)
RECORD = re.compile(r"^(\d+) (req|rep|ool|rool|send)(?: (\w+))? (.*)$")


class Record:
    def __init__(self, kind, name, fields, ms=0):
        self.kind, self.name, self.fields, self.ms = kind, name, fields, ms
        self.data = bytearray()


def parse(text):
    """The records of one recording, in order."""
    records, current = [], None
    for line in text.splitlines():
        match = HEXLINE.match(line)
        if match and current is not None:
            current.data.extend(bytes.fromhex(match.group(2).replace(" ", "")))
            continue
        match = RECORD.match(line)
        if match:
            fields = dict(re.findall(r"(\w+)=(\S+)", match.group(4)))
            current = Record(match.group(2), (match.group(3) or "")[2:] if match.group(3) else "", fields, int(match.group(1)))
            records.append(current)
    return records


class Call:
    """A request, the reply the same thread built for it, and the out-of-line regions saved for the request."""

    def __init__(self, request):
        self.request, self.reply, self.ool, self.rool = request, None, {}, {}

    @property
    def name(self):
        return self.request.name

    @property
    def local(self):
        return self.request.fields.get("local", "?")

    @property
    def msgh_id(self):
        return int(self.request.fields["id"])


def calls(records):
    """Pair each request with its reply and out-of-line records (same thread, same routine, next in order)."""
    open_by_thread, result = {}, []
    for record in records:
        tid = record.fields.get("tid")
        if record.kind == "req":
            call = Call(record)
            open_by_thread[tid] = call
            result.append(call)
        elif record.kind == "rep" and tid in open_by_thread:
            call = open_by_thread[tid]
            if call.reply is None and call.name == record.name:
                call.reply = record
        elif record.kind == "rool" and tid in open_by_thread:
            # A reply's out-of-line region: recorded after the request's records and before its `rep`.
            call = open_by_thread[tid]
            if call.name == record.name:
                call.rool[int(record.fields.get("index", 0))] = bytes(record.data)
        elif record.kind == "ool" and tid in open_by_thread:
            call = open_by_thread[tid]
            if call.name == record.name:
                call.ool[int(record.fields.get("index", 0))] = bytes(record.data)
    return result


def typed_ids():
    """Message ids that the crates in crates/skylight-protocol have typed: `Name = N` in a `request!`, or `const ID: MessageId = MessageId(N)`."""
    ids = set()
    for path in ROOT.glob("crates/skylight-protocol/*/src/**/*.rs"):
        text = path.read_text()
        for pattern in (TYPED_BY_HAND, TYPED_BY_MACRO):
            ids.update(int(n) for n in pattern.findall(text))
    return ids


def words(data):
    usable = len(data) - len(data) % 4
    return list(struct.unpack_from("<%dI" % (usable // 4), data, 0))


def descriptors(data):
    """A one-line summary of a complex message's descriptors."""
    if len(data) < 28 or not words(data)[0] & 0x80000000:
        return "simple"
    count, at, parts = struct.unpack_from("<I", data, 24)[0], 28, []
    for _ in range(count):
        if at + 12 > len(data):
            parts.append("truncated")
            break
        kind = data[at + 11]
        if kind == 0:
            name, = struct.unpack_from("<I", data, at)
            parts.append("port name=%#x disposition=%d" % (name, data[at + 10]))
            at += 12
        elif kind in (1, 3):
            size, = struct.unpack_from("<I", data, at + 12)
            parts.append("ool size=%d deallocate=%d copy=%d" % (size, data[at + 8], data[at + 9]))
            at += 16
        else:
            parts.append("descriptor type %d" % kind)
            break
    return "complex, %d descriptor(s): %s" % (count, "; ".join(parts))


def table(samples, label, limit):
    """Aligned words of messages of one size, with a marker per word."""
    by_size = collections.defaultdict(list)
    for data in samples:
        by_size[len(data)].append(data)
    lines = []
    for size in sorted(by_size):
        group = by_size[size]
        lines.append("%s, %d bytes (%d sample%s)" % (label, size, len(group), "" if len(group) == 1 else "s"))
        columns = [words(data) for data in group[:limit]]
        for index in range(size // 4):
            values = [col[index] for col in columns if index < len(col)]
            every = [words(data)[index] for data in group]
            marker = "=" if len(set(every)) == 1 else "~"
            note = " header" if index < 6 else ""
            lines.append("  %3d %s %s%s" % (index * 4, marker, " ".join("%08x" % v for v in values), note))
        tail = size % 4
        if tail:
            lines.append("  (%d trailing byte(s) not shown)" % tail)
    return lines


def report(selected, limit):
    out = []
    sizes = collections.Counter(len(call.request.data) for call in selected)
    out.append("request sizes: " + ", ".join("%d x%d" % (size, count) for size, count in sorted(sizes.items())))
    out += table([bytes(call.request.data) for call in selected], "request", limit)
    replies = [bytes(call.reply.data) for call in selected if call.reply is not None]
    out.append("")
    out.append("replies: %d of %d requests have one" % (len(replies), len(selected)))
    if len(replies) < len(selected):
        out.append("WARNING %d request(s) have no `rep` record. That does not mean the routine has no reply (the recording's"
                   " return probe can miss a tail-jumping stub): check the request's reply port and the stub." % (len(selected) - len(replies)))
    if replies:
        out.append("first reply: " + descriptors(replies[0]))
        out += table(replies, "reply", limit)
    out.append("")
    out.append("request: " + descriptors(bytes(selected[0].request.data)))
    for index in sorted({i for call in selected for i in call.ool}):
        payloads = [call.ool[index] for call in selected if index in call.ool]
        out.append("out-of-line region %d: %d sample(s), sizes %s" % (index, len(payloads), sorted({len(p) for p in payloads})))
        for payload in payloads[:limit]:
            out.append("  %s%s" % (payload[:64].hex(" "), " ..." if len(payload) > 64 else ""))
    for index in sorted({i for call in selected for i in call.rool}):
        payloads = [call.rool[index] for call in selected if index in call.rool]
        out.append("reply out-of-line region %d: %d sample(s), sizes %s" % (index, len(payloads), sorted({len(p) for p in payloads})))
        for payload in payloads[:limit]:
            out.append("  %s%s" % (payload[:64].hex(" "), " ..." if len(payload) > 64 else ""))
    return "\n".join(out)


def listing(all_calls, port):
    typed = typed_ids()
    order = collections.OrderedDict()
    for call in all_calls:
        if port and call.local != port:
            continue
        ports = order.setdefault(call.local, collections.OrderedDict())
        entry = ports.setdefault(call.name, [0, set(), call.msgh_id, 0])
        entry[0] += 1
        entry[1].add(len(call.request.data))
        entry[3] += call.reply is None
    lines = []
    for local, routines in order.items():
        lines.append("port local=%s: %d routines" % (local, len(routines)))
        for name, (count, sizes, msgh_id, unanswered) in routines.items():
            mark = "typed" if msgh_id in typed else "     "
            # A request with no `rep` record is not a request without a reply: the stub may leave through a tail jump
            # and miss the return probe (29578 does). Check the header's reply port and the server stub before trusting it.
            note = "  NO-REP %d/%d" % (unanswered, count) if unanswered else ""
            lines.append("  %s %5d %-55s x%-4d sizes %s%s" % (mark, msgh_id, name, count, sorted(sizes), note))
    return "\n".join(lines)


MINI = """\
1000 req _XGetThing tid=1 id=29999 size=36 bits=0x1112 remote=0x100 local=0xaa

             0  1  2  3  4  5  6  7  8  9  a  b  c  d  e  f  0123456789abcdef
         0: 12 11 00 00 24 00 00 00 00 01 00 00 aa 00 00 00  ................
        10: 00 00 00 00 2f 75 00 00 00 00 00 00 01 00 00 00  ................
        20: 07 00 00 00                                      ....

1000 rool _XGetThing tid=1 index=0 size=4

             0  1  2  3  4  5  6  7  8  9  a  b  c  d  e  f  0123456789abcdef
         0: de ad be ef                                      ....

1000 rep _XGetThing tid=1 id=30099 size=40 bits=0x80000012 retcode=0

             0  1  2  3  4  5  6  7  8  9  a  b  c  d  e  f  0123456789abcdef
         0: 12 00 00 80 28 00 00 00 00 01 00 00 00 00 00 00  ................
        10: 00 00 00 00 93 75 00 00 01 00 00 00 03 21 00 00  ................
        20: 00 00 00 00 00 00 14 00                          ........

1001 req _XGetThing tid=1 id=29999 size=36 bits=0x1112 remote=0x200 local=0xaa

             0  1  2  3  4  5  6  7  8  9  a  b  c  d  e  f  0123456789abcdef
         0: 12 11 00 00 24 00 00 00 00 02 00 00 aa 00 00 00  ................
        10: 00 00 00 00 2f 75 00 00 00 00 00 00 01 00 00 00  ................
        20: 09 00 00 00                                      ....

1001 rep _XGetThing tid=1 id=30099 size=40 bits=0x80000012 retcode=0

             0  1  2  3  4  5  6  7  8  9  a  b  c  d  e  f  0123456789abcdef
         0: 12 00 00 80 28 00 00 00 00 02 00 00 00 00 00 00  ................
        10: 00 00 00 00 93 75 00 00 01 00 00 00 03 21 00 00  ................
        20: 00 00 00 00 00 00 14 00                          ........

1002 req _XOther tid=2 id=29500 size=24 bits=0x1112 remote=0x300 local=0xbb

             0  1  2  3  4  5  6  7  8  9  a  b  c  d  e  f  0123456789abcdef
         0: 12 11 00 00 18 00 00 00 00 03 00 00 bb 00 00 00  ................
        10: 00 00 00 00 3c 74 00 00                          ....<t..
"""


def self_test():
    records = parse(MINI)
    assert [r.kind for r in records] == ["req", "rool", "rep", "req", "rep", "req"], records
    all_calls = calls(records)
    assert [c.name for c in all_calls] == ["GetThing", "GetThing", "Other"]
    assert all_calls[0].reply is not None and all_calls[2].reply is None
    selected = [c for c in all_calls if c.name == "GetThing"]
    text = report(selected, 5)
    assert "request sizes: 36 x2" in text, text
    assert "  32 ~ 00000007 00000009" in text, text  # the one word that differs
    assert "  28 = 00000001 00000001" in text, text
    assert "complex, 1 descriptor(s): port name=0x2103 disposition=20" in text, text
    listed = listing(all_calls, None)
    assert "port local=0xaa: 1 routines" in listed and "GetThing" in listed and "x2" in listed, listed
    assert "port local=0xbb" in listed
    assert "Other" in listed and "NO-REP 1/1" in listed, listed
    assert all_calls[0].rool == {0: bytes.fromhex("deadbeef")} and not all_calls[1].rool
    assert "reply out-of-line region 0: 1 sample(s), sizes [4]" in text and "de ad be ef" in text, text
    assert 29463 in typed_ids()  # CreateWindow, written by hand
    assert {29339, 29248} <= typed_ids()  # GetKeyFocusProcess and SetWindowProperty, from `request!`
    print("self-test ok", file=sys.stderr)
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("recordings", nargs="*", type=Path)
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--routine")
    ap.add_argument("--port-local")
    ap.add_argument("--max", type=int, default=6, help="samples shown per table (default 6)")
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()
    if args.self_test:
        return self_test()
    if not args.recordings or not (args.list or args.routine):
        ap.error("give RECORDING... and --list or --routine NAME")
    all_calls = []
    for path in args.recordings:
        all_calls += calls(parse(path.read_text(errors="replace")))
    if args.list:
        print(listing(all_calls, args.port_local))
        return 0
    selected = [c for c in all_calls if c.name == args.routine and (not args.port_local or c.local == args.port_local)]
    if not selected:
        print("no call of %s%s in the recordings" % (args.routine, " on " + args.port_local if args.port_local else ""), file=sys.stderr)
        return 1
    print(report(selected, args.max))
    return 0


if __name__ == "__main__":
    sys.exit(main())
