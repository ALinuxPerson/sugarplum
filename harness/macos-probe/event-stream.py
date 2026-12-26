#!/usr/bin/env python3
"""Decode the event streams WindowServer sends its clients, from recordings of ws-mig.d (goal 27, events).

Usage:
  event-stream.py RECORDING... [--timeline] [--client BUNDLE|--connection 0x..] [--limit N]
  event-stream.py RECORDING --fixture > rust/crates/skylight-protocol/connection/src/recorded/event-streams-paired-3.txt
  event-stream.py --self-test

RECORDING is a `ws-dtrace.txt` that harness/macos-probe/ws-mig.d wrote. Every `GetPortStreamOutofline` reply carries
its events as one out-of-line region (the `rool` record, at most 8192 bytes saved; a longer one is reported as cut).

Stream format (little-endian), as far as the recordings show:
  stream  = record*
  record  = u32 kind, u32 len, then `len` bytes
  kind 0  = an event: a u32 format word (3 in every sample), then fields until the end of the record
  kind 1  = a connection notification: u32 notification type, then a payload
  field   = u32 key (id = key & 0x3fff, type = key >> 14 & 3, count = key >> 16), then `count` values:
            type 0: 8-byte integers, type 1: 4-byte integers, type 3: 4-byte big-endian IEEE floats (type 2 not seen)

Output, in order:
  clients     one line per connection: its id (WindowServer's name for the connection port), bundle, event port, streams
  events      per event type (field 55): which fields appear with their (type, count) and whether each is constant
              (the value) or varies (the range and the number of distinct values)
  notifications per notification type: records, payload sizes and the first payload words
  --fixture   instead of the report, one stream per line as hex, with `#` header lines: the fixture of
              rust/crates/skylight-protocol/connection/src/event_stream.rs (a stream that the recording cut short is left out and named)
  --timeline  the order of everything on one client's connection: its requests (those `--calls` matches; by default
              activation, focus and window order), the wakeups sent to its event port, and each stream record, with
              the milliseconds since the first line. `--client` takes a bundle identifier (the last match wins when
              several connections share one), `--connection` an id.
"""
import argparse
import collections
import importlib.util
import re
import struct
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent

KIND_EVENT, KIND_NOTIFICATION = 0, 1

# The requests `--timeline` shows unless `--calls` says otherwise: what changes activation, focus and window order.
DEFAULT_CALLS = r"^(CreateApplication|SetFrontProcess|OrderFrontConditionally|GetKeyFocusProcess|GetTypingFocusProcess|EnsureSpaceSwitchToActiveProcess|CreateWindow|DeleteWindow|WindowIsOrderedIn|OrderWindow.*|SetWindowLevel|SetKeyTranslationTable|SetWindowEventMask)$"
FIELD_EVENT_TYPE = 55

# Names of the event types (field 55) as far as the recordings and the kit-defined subtypes tell. The numbers are
# NSEvent's, except 19 and 21, which the recordings show without a location and which are not understood yet.
EVENT_TYPES = {
    0: "null", 1: "leftMouseDown", 2: "leftMouseUp", 3: "rightMouseDown", 4: "rightMouseUp", 5: "mouseMoved",
    6: "leftMouseDragged", 7: "rightMouseDragged", 8: "mouseEntered", 9: "mouseExited", 10: "keyDown", 11: "keyUp",
    12: "flagsChanged", 13: "kitDefined", 14: "systemDefined", 15: "applicationDefined", 16: "periodic",
    17: "cursorUpdate", 22: "scrollWheel", 25: "otherMouseDown", 26: "otherMouseUp", 27: "otherMouseDragged",
}


def load_samples():
    """mig-samples.py has the recording parser (its name has a dash, so it is loaded by path)."""
    sys.dont_write_bytecode = True  # no __pycache__ next to the scripts
    spec = importlib.util.spec_from_file_location("mig_samples", HERE / "mig-samples.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class Field:
    def __init__(self, fid, ftype, values):
        self.fid, self.ftype, self.values = fid, ftype, values

    def shown(self):
        if self.ftype == 3:
            return tuple(round(struct.unpack(">f", struct.pack("<I", v))[0], 3) for v in self.values)
        return tuple(self.values)


class Record:
    """One stream record: an event (fields) or a notification (type and payload words)."""

    def __init__(self, kind, body):
        self.kind, self.body = kind, body
        self.version = None
        self.fields = []
        self.notification = None
        self.payload = b""
        self.problem = None

    @property
    def event_type(self):
        for field in self.fields:
            if field.fid == FIELD_EVENT_TYPE and field.values:
                return field.values[0]
        return None

    def get(self, fid):
        for field in self.fields:
            if field.fid == fid:
                return field.shown()
        return None


def decode_fields(body):
    """The version word and the fields of an event body. Returns (version, fields, problem)."""
    if len(body) < 4:
        return None, [], "event shorter than its format word"
    version = struct.unpack_from(">I", body, 0)[0]
    fields, at = [], 4
    while at < len(body):
        if at + 4 > len(body):
            return version, fields, "field key cut off at %d" % at
        key = struct.unpack_from("<I", body, at)[0]
        at += 4
        fid, ftype, count = key & 0x3FFF, (key >> 14) & 3, key >> 16
        width = 8 if ftype == 0 else 4
        if at + count * width > len(body):
            return version, fields, "field %d wants %d values past the end" % (fid, count)
        fmt = "<%d%s" % (count, "Q" if width == 8 else "I")
        fields.append(Field(fid, ftype, list(struct.unpack_from(fmt, body, at))))
        at += count * width
    return version, fields, None


def decode_stream(data):
    """Records of one stream. A malformed tail ends the list with a record whose `problem` is set."""
    records, at = [], 0
    while at < len(data):
        if at + 8 > len(data):
            bad = Record(None, data[at:])
            bad.problem = "header cut off at %d" % at
            records.append(bad)
            break
        kind, length = struct.unpack_from("<II", data, at)
        if at + 8 + length > len(data):
            bad = Record(kind, data[at + 8:])
            bad.problem = "length %d runs past the end at %d" % (length, at)
            records.append(bad)
            break
        body = data[at + 8 : at + 8 + length]
        record = Record(kind, body)
        if kind == KIND_EVENT:
            record.version, record.fields, record.problem = decode_fields(body)
        elif kind == KIND_NOTIFICATION:
            if len(body) < 4:
                record.problem = "notification shorter than its type word"
            else:
                record.notification = struct.unpack_from("<I", body, 0)[0]
                record.payload = body[4:]
        else:
            record.problem = "unknown kind %d" % kind
        records.append(record)
        at += 8 + length
    return records


class Stream:
    def __init__(self, ms, local, data, size):
        self.ms, self.local, self.data, self.size = ms, local, data, size
        self.records = decode_stream(data)

    @property
    def cut(self):
        return len(self.data) < self.size


class Client:
    def __init__(self, cid, bundle, event_port):
        self.cid, self.bundle, self.event_port = cid, bundle, event_port
        self.streams = 0


def connections(calls):
    """Every NewConnectionPort the recording completed: connection id, bundle and the event port's name.

    The request has the event port's descriptor at offset 28 and the NDR record, the array offset and its count at 40,
    48 and 52; the reply repeats the connection id at 48 (see rust/crates/skylight-protocol/handshake/src/)."""
    clients = {}
    for call in calls:
        if call.name != "NewConnectionPort" or call.reply is None:
            continue
        request, reply = bytes(call.request.data), bytes(call.reply.data)
        if len(request) < 56 or len(reply) < 52:
            continue
        port = struct.unpack_from("<I", request, 28)[0]
        count = struct.unpack_from("<I", request, 52)[0]
        bundle = request[56 : 56 + max(count - 1, 0)].decode("utf-8", "replace")
        cid = struct.unpack_from("<I", reply, 48)[0]
        clients[cid] = Client(cid, bundle, port)
    return clients


def streams_of(records, clients):
    """The streams of every `GetPortStreamOutofline` reply (the request's `local` names the connection)."""
    result, pending = [], {}
    for record in records:
        tid = record.fields.get("tid")
        if record.kind == "req":
            pending[tid] = record
        elif record.kind == "rool" and record.name == "GetPortStreamOutofline" and record.fields.get("index") == "0":
            request = pending.get(tid)
            size = int(record.fields["size"])
            if size == 0:
                continue
            # The recording misses the request that follows a stub that leaves by a tail jump (SetProcessNotifyInterests,
            # AppShowHideOp; see ws-mig.d), so such a reply has no request of its own: its connection is not known.
            known = request is not None and request.name == "GetPortStreamOutofline"
            local = int(request.fields["local"], 16) if known else None
            result.append(Stream(record.ms, local, bytes(record.data[:size]), size))
            if local in clients:
                clients[local].streams += 1
    return result


def describe(values):
    """`=value` for a constant, else `min..max (n values)`."""
    if len(values) == 1:
        return "=%s" % (fmt_value(next(iter(values))),)
    ordered = sorted(values, key=repr)
    try:
        ordered = sorted(values)
    except TypeError:
        pass
    return "%s..%s (%d values)" % (fmt_value(ordered[0]), fmt_value(ordered[-1]), len(values))


def fmt_value(value):
    if isinstance(value, tuple) and len(value) == 1:
        return str(value[0])
    if isinstance(value, tuple):
        return "(%s)" % ", ".join(str(v) for v in value)
    return str(value)


def event_report(streams):
    by_type = collections.defaultdict(lambda: collections.defaultdict(collections.Counter))
    totals, problems = collections.Counter(), []
    for stream in streams:
        for record in stream.records:
            if record.problem:
                problems.append("%s: %s" % (record.kind, record.problem))
            if record.kind != KIND_EVENT or record.event_type is None:
                continue
            totals[record.event_type] += 1
            for field in record.fields:
                by_type[record.event_type][(field.fid, field.ftype, len(field.values))][field.shown()] += 1
    lines = []
    for etype in sorted(totals):
        lines.append("event type %d %s: %d records" % (etype, EVENT_TYPES.get(etype, "?"), totals[etype]))
        for (fid, ftype, count), values in sorted(by_type[etype].items()):
            total = sum(values.values())
            absent = "" if total == totals[etype] else " in %d of %d" % (total, totals[etype])
            lines.append("  %3d type %d x%d %s%s" % (fid, ftype, count, describe(set(values)), absent))
    return lines, problems


def notification_report(streams):
    by_type = collections.defaultdict(list)
    for stream in streams:
        for record in stream.records:
            if record.kind == KIND_NOTIFICATION and record.notification is not None:
                by_type[record.notification].append(record.payload)
    lines = []
    for ntype in sorted(by_type):
        payloads = by_type[ntype]
        sizes = collections.Counter(len(p) for p in payloads)
        first = payloads[0]
        words = struct.unpack_from("<%dI" % min(len(first) // 4, 6), first, 0)
        lines.append("notification %d: %d records, payload sizes %s, first words %s" % (
            ntype, len(payloads), ", ".join("%d x%d" % kv for kv in sorted(sizes.items())),
            " ".join("%x" % w for w in words)))
    return lines


def all_fields(record):
    return " ".join("%d=%s" % (f.fid, fmt_value(f.shown() if len(f.values) != 1 else f.shown()[0])) for f in record.fields)


def event_line(record, detail=False):
    if detail:
        return "event %s(%s) %s" % (record.event_type, EVENT_TYPES.get(record.event_type, "?"), all_fields(record))
    etype = record.event_type
    parts = ["event %s(%s)" % (etype, EVENT_TYPES.get(etype, "?"))]
    for fid, label in ((51, "win"), (52, "conn"), (85, "conn2"), (56, "loc"), (59, "flags"), (83, "sub"), (9, "key"),
                       (1, "click"), (63, "btn")):
        shown = record.get(fid)
        if shown is not None:
            parts.append("%s=%s" % (label, fmt_value(shown if len(shown) > 1 else shown[0])))
    data = record.get(84)
    if data is not None:
        used = list(data)
        while used and used[-1] == 0:
            used.pop()
        parts.append("data=%s" % (used,))
    return " ".join(parts)


def timeline(records, clients, streams, cid, limit, calls=DEFAULT_CALLS, detail=False):
    """Requests, wakeups and stream records of one connection, in file order."""
    client = clients.get(cid)
    port = client.event_port if client else None
    out, first, by_ms = [], None, {}
    for stream in streams:
        by_ms.setdefault((stream.ms, stream.local), []).append(stream)
    pending = {}
    for record in records:
        tid = record.fields.get("tid")
        line = None
        if record.kind == "req":
            pending[tid] = record
            if record.fields.get("local") == "0x%x" % cid and re.search(calls, record.name):
                line = "-> %s" % record.name
        elif record.kind == "send" and record.fields.get("id") == "0" and record.fields.get("remote") == "0x%x" % (port or -1):
            line = "WAKE"
        elif record.kind == "rool" and record.name == "GetPortStreamOutofline" and record.fields.get("index") == "0":
            request = pending.get(tid)
            if request is not None and request.fields.get("local") == "0x%x" % cid and record.fields.get("size") != "0":
                for stream in by_ms.get((record.ms, cid), [])[:1]:
                    for item in stream.records:
                        if item.kind == KIND_EVENT:
                            out.append((record.ms, "<- " + event_line(item, detail)))
                        elif item.kind == KIND_NOTIFICATION:
                            out.append((record.ms, "<- notification %s payload=%s" % (item.notification, item.payload[:12].hex(" "))))
                        else:
                            out.append((record.ms, "<- bad record: %s" % item.problem))
                    by_ms[(record.ms, cid)].pop(0)
        if line:
            out.append((record.ms, line))
    if not out:
        return ["no records for connection 0x%x" % cid]
    first = out[0][0]
    lines = ["%+7d ms  %s" % (ms - first, text) for ms, text in out]
    if limit and len(lines) > limit:
        lines = lines[:limit] + ["... %d more" % (len(lines) - limit)]
    return lines


def client_lines(clients, streams):
    lines = []
    for client in sorted(clients.values(), key=lambda c: c.cid):
        lines.append("connection 0x%x %-55s event port 0x%x, %d streams" % (client.cid, client.bundle, client.event_port, client.streams))
    cut = sum(s.cut for s in streams)
    unknown = sum(s.local is None for s in streams)
    lines.append("%d streams in all, %d records%s%s" % (
        len(streams), sum(len(s.records) for s in streams),
        ", %d cut at the recording's limit" % cut if cut else "",
        ", %d of an unrecorded connection" % unknown if unknown else ""))
    return lines


def fixture(path):
    """The streams of one recording as hex lines, in order, with a `#` header."""
    samples = load_samples()
    records = samples.parse(Path(path).read_text(errors="replace"))
    streams = streams_of(records, connections(samples.calls(records)))
    whole = [stream for stream in streams if not stream.cut and not any(r.problem for r in stream.records)]
    out = [
        "# Every non-empty GetPortStreamOutofline reply of %s, one stream per line as hex (little-endian records; see" % Path(path).parent.name,
        "# crates/skylight-protocol/connection/src/event_stream.rs). Written by harness/macos-probe/event-stream.py --fixture. %d streams, %d records%s." % (
            len(whole), sum(len(s.records) for s in whole),
            "; %d cut short or malformed and left out" % (len(streams) - len(whole)) if len(whole) != len(streams) else ""),
    ]
    out += [stream.data.hex() for stream in whole]
    return "\n".join(out)


def analyse(paths, args):
    samples = load_samples()
    out = []
    for path in paths:
        records = samples.parse(Path(path).read_text(errors="replace"))
        calls = samples.calls(records)
        clients = connections(calls)
        streams = streams_of(records, clients)
        out.append("== %s" % path)
        out += client_lines(clients, streams)
        lines, problems = event_report(streams)
        out += lines
        out += notification_report(streams)
        if problems:
            out.append("%d malformed records, first: %s" % (len(problems), problems[0]))
        if args.timeline:
            cid = args.connection
            if args.client:
                matching = [c.cid for c in clients.values() if c.bundle == args.client]
                cid = matching[-1] if matching else None
            if cid is None:
                out.append("--timeline needs --client BUNDLE or --connection ID that exists in the recording")
            else:
                out.append("-- timeline of connection 0x%x" % cid)
                out += timeline(records, clients, streams, cid, args.limit, args.calls, args.detail)
    return "\n".join(out)


def encode_field(fid, ftype, values):
    width = 8 if ftype == 0 else 4
    key = fid | (ftype << 14) | (len(values) << 16)
    return struct.pack("<I", key) + b"".join(struct.pack("<Q" if width == 8 else "<I", v) for v in values)


def encode_event(fields):
    body = struct.pack(">I", 3) + b"".join(encode_field(*f) for f in fields)
    return struct.pack("<II", KIND_EVENT, len(body)) + body


def encode_notification(ntype, payload):
    body = struct.pack("<I", ntype) + payload
    return struct.pack("<II", KIND_NOTIFICATION, len(body)) + body


def float_bits(value):
    return struct.unpack("<I", struct.pack(">f", value))[0]


def dump_hex(data):
    lines = ["", "             0  1  2  3  4  5  6  7  8  9  a  b  c  d  e  f  0123456789abcdef"]
    for off in range(0, len(data), 16):
        chunk = data[off : off + 16]
        lines.append("  %8x: %-48s %s" % (off, " ".join("%02x" % b for b in chunk) + " ", "".join(chr(b) if 32 <= b < 127 else "." for b in chunk)))
    return "\n".join(lines) + "\n"


def self_test():
    down = encode_event([(55, 1, [1]), (56, 3, [float_bits(12.5), float_bits(300.0)]), (58, 0, [123456789012]),
                         (59, 1, [0x100000]), (51, 1, [63]), (52, 1, [0x3333]), (85, 1, [0x3333]), (999, 1, [])])
    up = encode_event([(55, 1, [2]), (56, 3, [float_bits(12.5), float_bits(300.0)]), (58, 0, [123456789999]),
                       (59, 1, [0]), (51, 1, [63]), (52, 1, [0x3333]), (85, 1, [0x3333])])
    kit = encode_event([(55, 1, [13]), (83, 1, [23]), (84, 1, [0] * 15)])
    note = encode_notification(1508, struct.pack("<III", 7, 1, 2))
    stream = down + up + kit + note
    decoded = decode_stream(stream)
    assert [r.kind for r in decoded] == [0, 0, 0, 1], decoded
    assert [r.event_type for r in decoded[:3]] == [1, 2, 13]
    assert decoded[0].get(56) == (12.5, 300.0), decoded[0].get(56)
    assert decoded[0].get(58) == (123456789012,) and decoded[0].version == 3
    assert decoded[3].notification == 1508 and decoded[3].payload == struct.pack("<III", 7, 1, 2)
    assert decode_stream(b"") == []
    # Malformed tails end the list with a problem instead of raising.
    assert decode_stream(stream[:5])[-1].problem
    assert decode_stream(down[:-1])[-1].problem
    assert decode_stream(struct.pack("<II", 7, 0))[0].problem
    assert decode_stream(struct.pack("<II", 0, 2) + b"\x00\x00")[0].problem
    count_past_end = struct.pack("<II", 0, 12) + struct.pack(">I", 3) + struct.pack("<I", 55 | (1 << 14) | (3 << 16)) + b"\x00" * 4
    assert "past the end" in decode_stream(count_past_end)[0].problem

    mini = "\n".join([
        "1000 req _XNewConnectionPort tid=1 id=29800 size=64 bits=0x80001112 remote=0x100 local=0x1c03",
        dump_hex(struct.pack("<6I", 0x80001112, 64, 0x100, 0x1c03, 0, 29800) + struct.pack("<I", 1)
                 + struct.pack("<III", 0xA14B, 0, 0x00110000) + struct.pack("<II", 0, 1) + struct.pack("<II", 0, 12)
                 + b"com.apple.x\x00"),
        "1001 rep _XNewConnectionPort tid=1 id=29900 size=52 bits=0x80000012 retcode=0",
        dump_hex(struct.pack("<6I", 0x80000012, 52, 0x100, 0, 0, 29900) + struct.pack("<I", 1) + struct.pack("<III", 0x3333, 0, 0x00140000)
                 + struct.pack("<II", 0, 1) + struct.pack("<I", 0x3333)),
        "1090 send tid=9 id=0 size=24 bits=0x130013 remote=0xa14b local=0x0 option=0x11",
        "1100 req _XGetPortStreamOutofline tid=2 id=29317 size=24 bits=0x1112 remote=0x200 local=0x3333",
        "1100 rool _XGetPortStreamOutofline tid=2 index=0 size=%d" % len(stream),
        dump_hex(stream),
        "1100 rep _XGetPortStreamOutofline tid=2 id=29417 size=40 bits=0x80000012 retcode=0",
        "1101 req _XGetPortStreamOutofline tid=2 id=29317 size=24 bits=0x1112 remote=0x200 local=0x3333",
        "1101 rool _XGetPortStreamOutofline tid=2 index=0 size=0",
    ])
    samples = load_samples()
    recs = samples.parse(mini)
    clients = connections(samples.calls(recs))
    assert list(clients) == [0x3333] and clients[0x3333].bundle == "com.apple.x" and clients[0x3333].event_port == 0xA14B, clients
    streams = streams_of(recs, clients)
    assert len(streams) == 1 and streams[0].local == 0x3333 and len(streams[0].records) == 4 and not streams[0].cut
    lines, problems = event_report(streams)
    text = "\n".join(lines)
    assert not problems
    assert "event type 1 leftMouseDown: 1 records" in text and "  56 type 3 x2 =(12.5, 300.0)" in text, text
    assert "event type 13 kitDefined: 1 records" in text and "  83 type 1 x1 =23" in text, text
    assert "notification 1508: 1 records, payload sizes 12 x1, first words 7 1 2" in "\n".join(notification_report(streams))
    tl = "\n".join(timeline(recs, clients, streams, 0x3333, 0))
    assert "WAKE" in tl and "<- event 1(leftMouseDown) win=63 conn=13107" in tl, tl
    assert tl.index("WAKE") < tl.index("<- event 1"), tl
    assert "<- notification 1508" in tl, tl
    path = Path(tempfile.mkdtemp()) / "run" / "ws-dtrace.txt"
    path.parent.mkdir()
    path.write_text(mini)
    lines = fixture(path).splitlines()
    assert lines[0].startswith("# Every non-empty") and "1 streams, 4 records" in lines[1], lines
    assert len(lines) == 3 and bytes.fromhex(lines[2]) == stream, lines
    print("self-test ok", file=sys.stderr)
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("recordings", nargs="*", type=Path)
    ap.add_argument("--timeline", action="store_true", help="the order of requests, wakeups and records on one connection")
    ap.add_argument("--client", help="bundle identifier of the connection to follow")
    ap.add_argument("--connection", type=lambda text: int(text, 0), help="connection id (WindowServer's port name)")
    ap.add_argument("--calls", default=DEFAULT_CALLS, help="regex of the request names the timeline shows ('.' for all)")
    ap.add_argument("--detail", action="store_true", help="print every field of each event in the timeline")
    ap.add_argument("--limit", type=int, default=0, help="most timeline lines (default all)")
    ap.add_argument("--fixture", action="store_true", help="write the recording's streams as the Rust fixture")
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()
    if args.self_test:
        return self_test()
    if not args.recordings:
        ap.error("give RECORDING... or --self-test")
    if args.fixture:
        if len(args.recordings) != 1:
            ap.error("--fixture takes one RECORDING")
        print(fixture(args.recordings[0]))
        return 0
    print(analyse(args.recordings, args))
    return 0


if __name__ == "__main__":
    sys.exit(main())
