#!/usr/bin/env python3
"""Decode WindowServer's MIG messages from recordings of ws-mig.d, one routine at a time.

Usage:
  mig-samples.py RECORDING... --list [--port-local 0x..]
  mig-samples.py RECORDING... --routine NAME [--port-local 0x..] [--max N]
  mig-samples.py --self-test

RECORDING is a `ws-dtrace.txt` that harness/macos-probe/ws-mig.d wrote (its header documents the records: `req`,
`rep`, `ool` and `send`). `--port-local` keeps the requests that arrived on one port (WindowServer's name for it:
the session port, or a client's connection port).

--list     every routine with its call count and saved request sizes (and NO-REP n/m: requests without a `rep` record, which is not proof of no reply), in first-use order per port, and whether
           rust/crates/skylight-protocol already has it typed (a `request!` or a `const ID: MessageId = MessageId(N)` in the source tree).
--routine  for one routine: the distinct request sizes, then the request and the reply as aligned 4-byte words
           across the samples, each word marked `=` if it is the same in every sample and `~` if it varies (the
           first six words are the header: bits, size, remote port, local port, voucher, id), the descriptors of
           the first sample, and the out-of-line payloads the recording saved for each request.

A record can have fewer bytes than its `size=`: ws-mig.d saves only so many of each. Such a dump is cut short, and what is
missing is not zero. --list counts the calls with one (CUT n/m), and --routine warns of them and marks each with `cut`.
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

    @property
    def missing(self):
        """How many of the record's bytes the recording did not save."""
        return max(0, int(self.fields.get("size", 0)) - len(self.data))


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
        # How many bytes are missing of each out-of-line region that was cut short, by kind (`ool` or `rool`) and index.
        self.missing = {}

    def region(self, record):
        """Keep an out-of-line record."""
        index = int(record.fields.get("index", 0))
        getattr(self, record.kind)[index] = bytes(record.data)
        if record.missing:
            self.missing[record.kind, index] = record.missing

    @property
    def cut(self):
        """Whether any dump of the call was cut short."""
        return bool(self.missing or self.request.missing or (self.reply and self.reply.missing))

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
        elif record.kind in ("ool", "rool") and tid in open_by_thread:
            # A reply's out-of-line region is recorded after the request's records and before its `rep`.
            call = open_by_thread[tid]
            if call.name == record.name:
                call.region(record)
    return result


def typed_ids():
    """Message ids that the crates in rust/crates/skylight-protocol have typed: `Name = N` in a `request!`, or `const ID: MessageId = MessageId(N)`."""
    ids = set()
    for path in ROOT.glob("rust/crates/skylight-protocol/*/src/**/*.rs"):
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
    """Aligned words of the records of one saved length, with a marker per word."""
    by_size = collections.defaultdict(list)
    for record in samples:
        by_size[len(record.data)].append(record)
    lines = []
    for size in sorted(by_size):
        group = by_size[size]
        lines.append("%s, %d bytes (%d sample%s)" % (label, size, len(group), "" if len(group) == 1 else "s"))
        shown, every = group[:limit], [words(record.data) for record in group]
        if any(record.missing for record in shown):
            lines.append("      ! " + " ".join(("cut" if record.missing else "").ljust(8) for record in shown).rstrip())
        for index in range(size // 4):
            values = [data[index] for data in every]
            marker = "=" if len(set(values)) == 1 else "~"
            note = " header" if index < 6 else ""
            lines.append("  %3d %s %s%s" % (index * 4, marker, " ".join("%08x" % v for v in values[:limit]), note))
        tail = size % 4
        if tail:
            lines.append("  (%d trailing byte(s) not shown)" % tail)
    return lines


def warning(label, missing):
    """A line about the dumps that were cut short, if any were, from how many bytes each one lacks."""
    cut = [count for count in missing if count]
    if not cut:
        return []
    return ["WARNING %d of %d %s cut short, by up to %d bytes: what is missing is not zero" % (len(cut), len(missing), label, max(cut))]


def regions(selected, kind, label, limit):
    """The out-of-line regions of requests (`ool`) or replies (`rool`)."""
    out = []
    for index in sorted({i for call in selected for i in getattr(call, kind)}):
        having = [call for call in selected if index in getattr(call, kind)]
        payloads = [getattr(call, kind)[index] for call in having]
        missing = [call.missing.get((kind, index), 0) for call in having]
        out.append("%s %d: %d sample(s), sizes %s" % (label, index, len(payloads), sorted({len(p) for p in payloads})))
        out += warning("samples of it are", missing)
        for payload, lacking in list(zip(payloads, missing))[:limit]:
            mark = " cut, %d of %d bytes" % (len(payload), len(payload) + lacking) if lacking else ""
            out.append("  %s%s%s" % (payload[:64].hex(" "), " ..." if len(payload) > 64 else "", mark))
    return out


def report(selected, limit):
    out = []
    requests = [call.request for call in selected]
    sizes = collections.Counter(len(request.data) for request in requests)
    out.append("request sizes: " + ", ".join("%d x%d" % (size, count) for size, count in sorted(sizes.items())))
    out += warning("requests are", [request.missing for request in requests])
    out += table(requests, "request", limit)
    replies = [call.reply for call in selected if call.reply is not None]
    out.append("")
    out.append("replies: %d of %d requests have one" % (len(replies), len(selected)))
    out += warning("replies are", [reply.missing for reply in replies])
    if len(replies) < len(selected):
        out.append("WARNING %d request(s) have no `rep` record. That does not mean the routine has no reply (the recording's"
                   " return probe can miss a tail-jumping stub): check the request's reply port and the stub." % (len(selected) - len(replies)))
    if replies:
        out.append("first reply: " + descriptors(replies[0].data))
        out += table(replies, "reply", limit)
    out.append("")
    out.append("request: " + descriptors(bytes(selected[0].request.data)))
    out += regions(selected, "ool", "out-of-line region", limit)
    out += regions(selected, "rool", "reply out-of-line region", limit)
    return "\n".join(out)


def listing(all_calls, port):
    typed = typed_ids()
    order = collections.OrderedDict()
    for call in all_calls:
        if port and call.local != port:
            continue
        ports = order.setdefault(call.local, collections.OrderedDict())
        entry = ports.setdefault(call.name, [0, set(), call.msgh_id, 0, 0])
        entry[0] += 1
        entry[1].add(len(call.request.data))
        entry[3] += call.reply is None
        entry[4] += call.cut
    lines = []
    for local, routines in order.items():
        lines.append("port local=%s: %d routines" % (local, len(routines)))
        for name, (count, sizes, msgh_id, unanswered, cut) in routines.items():
            mark = "typed" if msgh_id in typed else "     "
            # A request with no `rep` record is not a request without a reply: the stub may leave through a tail jump
            # and miss the return probe (29578 does). Check the header's reply port and the server stub before trusting it.
            note = "  NO-REP %d/%d" % (unanswered, count) if unanswered else ""
            note += "  CUT %d/%d" % (cut, count) if cut else ""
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

# Four calls of a routine whose second request, third reply and fourth regions were cut short.
CUT = """\
1 req _XLong tid=1 id=29501 size=28 bits=0x1112 remote=0x100 local=0xaa
         0: 12 11 00 00 1c 00 00 00 00 01 00 00 aa 00 00 00  ................
        10: 00 00 00 00 3d 74 00 00 05 00 00 00              ........
2 req _XLong tid=1 id=29501 size=40 bits=0x1112 remote=0x100 local=0xaa
         0: 12 11 00 00 28 00 00 00 00 01 00 00 aa 00 00 00  ................
        10: 00 00 00 00 3d 74 00 00 06 00 00 00              ........
3 req _XLong tid=1 id=29501 size=24 bits=0x1112 remote=0x100 local=0xaa
         0: 12 11 00 00 18 00 00 00 00 01 00 00 aa 00 00 00  ................
        10: 00 00 00 00 3d 74 00 00                          ....
3 rep _XLong tid=1 id=29601 size=36 bits=0x12 retcode=0
         0: 12 00 00 00 24 00 00 00                          ........
4 req _XLong tid=1 id=29501 size=24 bits=0x1112 remote=0x100 local=0xaa
         0: 12 11 00 00 18 00 00 00 00 01 00 00 aa 00 00 00  ................
        10: 00 00 00 00 3d 74 00 00                          ....
4 ool _XLong tid=1 index=0 size=4
         0: de ad be ef                                      ....
4 ool _XLong tid=1 index=1 size=9
         0: ca fe                                            ..
4 rool _XLong tid=1 index=0 size=300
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
    assert "cut" not in text.lower() and "CUT" not in listed, text

    long = calls(parse(CUT))
    assert [c.request.missing for c in long] == [0, 12, 0, 0]
    assert [c.cut for c in long] == [False, True, True, True]
    assert long[3].missing == {("ool", 1): 7, ("rool", 0): 300}, long[3].missing
    assert long[3].ool == {0: bytes.fromhex("deadbeef"), 1: bytes.fromhex("cafe")} and long[3].rool == {0: b""}
    assert "x4    sizes [24, 28]  NO-REP 3/4  CUT 3/4" in listing(long, None), listing(long, None)
    text = report(long, 5)
    for line in (
        "WARNING 1 of 4 requests are cut short, by up to 12 bytes: what is missing is not zero",
        "      !          cut",  # the second of the two requests of 28 bytes
        "   24 ~ 00000005 00000006",
        "WARNING 1 of 1 replies are cut short, by up to 28 bytes: what is missing is not zero",
        "WARNING 1 of 1 samples of it are cut short, by up to 7 bytes: what is missing is not zero",
        "  de ad be ef",
        "  ca fe cut, 2 of 9 bytes",
        "WARNING 1 of 1 samples of it are cut short, by up to 300 bytes: what is missing is not zero",
    ):
        assert line in text.splitlines(), (line, text)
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
