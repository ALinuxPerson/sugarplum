#!/usr/bin/env python3
"""Extract Big Sur WindowServer's MIG message table from SkyLight (build 20G1443).

SkyLight's server half is a set of MIG subsystems (`*_subsystem` symbols). Each
is a `struct mig_subsystem` followed by one 40-byte routine descriptor per
message id; the descriptor's stub is the local symbol `__X<Routine>`. This tool
reads those tables from the image and disassembles the head of every stub to
recover the request size check MIG generates.

Usage:
  skylight-mig-table.py [--cache PATH] [--image PATH] [-o OUT.tsv]
                        [--check OUT.tsv] [--self-test]
  skylight-mig-table.py --rust OUT.rs [--tsv config/skylight-mig/20G1443.tsv]
  skylight-mig-table.py --check-rust OUT.rs [--tsv ...]

The last two render the checked-in table as the Rust routine table of `sugarplum-skylight-protocol-base`
(`crates/skylight-protocol/base/src/table.rs`) and check that it is current. They read the TSV, so they need no Apple media.

Needs `ipsw` (to extract SkyLight from the shared cache), `nm` and LLVM's
`objdump`: the Command Line Tools' if present, else an `objdump` on PATH that
says it is LLVM's (GNU's does not read these stubs). Nothing is installed or
written outside a temporary directory; the output holds only ids, Apple symbol
names and sizes. `--self-test` needs no Apple media.
"""
import argparse
import difflib
import re
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path
from uuid import UUID

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_CACHE = ROOT / "media/20G1443/dyld/dyld_shared_cache_x86_64"
CACHE_UUID = UUID("189a6052-c484-3fd5-80ef-60e6747735c8")
CACHE_SIZE = 2449473536
BUILD = "20G1443"
CLT_OBJDUMP = Path("/Library/Developer/CommandLineTools/usr/bin/objdump")

SUBSYSTEM_HEADER = 32  # server u64, start u32, end u32, maxsize u32, pad u32, reserved u64
ROUTINE_SIZE = 40  # impl u64, stub u64, argc u32, descr_count u32, arg_descr u64, max_reply u32, pad u32
MIG_BAD_ARGUMENTS = 0xFFFFFED0
COLUMNS = [
    "subsystem", "msgh_id", "reply_id", "routine", "argc", "descr_count",
    "max_reply_size", "min_request_size", "max_request_size", "request_size_kind", "request_complex",
]


class ToolError(Exception):
    pass


# --- Cache identity and image extraction ------------------------------------

def verify_cache(path):
    """Check the pinned header UUID and file size, as the other cache tools do."""
    if not path.is_file():
        raise ToolError(f"cache not found: {path}")
    if path.stat().st_size != CACHE_SIZE:
        raise ToolError(f"unexpected cache size {path.stat().st_size} (want {CACHE_SIZE})")
    with path.open("rb") as f:
        f.seek(88)
        if UUID(bytes=f.read(16)) != CACHE_UUID:
            raise ToolError("unexpected cache UUID")
        f.seek(0x10)
        mapping_off, mapping_count = struct.unpack("<II", f.read(8))
        if mapping_count < 1:
            raise ToolError("cache has no mappings")
        f.seek(mapping_off)
        (base,) = struct.unpack("<Q", f.read(8))
    return base


def extract_image(cache, outdir):
    # ipsw prints a harmless "failed to parse fixups" error but still writes the file.
    proc = subprocess.run(
        ["ipsw", "dyld", "extract", str(cache), "SkyLight", "--output", str(outdir)],
        capture_output=True, text=True)
    found = [p for p in Path(outdir).rglob("SkyLight") if p.is_file()]
    if not found:
        raise ToolError("ipsw did not produce SkyLight:\n" + proc.stdout + proc.stderr)
    return found[0]


# --- Mach-O and subsystem parsing -------------------------------------------

def parse_segments(data):
    magic, = struct.unpack_from("<I", data, 0)
    if magic != 0xFEEDFACF:
        raise ToolError("not a little-endian 64-bit Mach-O")
    ncmds, = struct.unpack_from("<I", data, 16)
    off, segs = 32, []
    for _ in range(ncmds):
        cmd, size = struct.unpack_from("<II", data, off)
        if cmd == 0x19:  # LC_SEGMENT_64
            name = data[off + 8:off + 24].rstrip(b"\0").decode()
            vmaddr, vmsize, fileoff, filesize = struct.unpack_from("<QQQQ", data, off + 24)
            segs.append((name, vmaddr, vmsize, fileoff, filesize))
        off += size
    return segs


def va_to_off(segs, va):
    for _, vmaddr, _, fileoff, filesize in segs:
        if vmaddr <= va < vmaddr + filesize:
            return fileoff + (va - vmaddr)
    return None


def nm_symbols(image):
    out = subprocess.run(["nm", str(image)], capture_output=True, text=True, check=True).stdout
    syms = {}
    for line in out.splitlines():
        parts = line.split()
        if len(parts) == 3 and parts[1] in "tTsSdD":
            syms.setdefault(int(parts[0], 16), []).append(parts[2])
    return syms


def derive_base(segs):
    """Fallback cache base when only an extracted image is given: 512 MiB below its first segment."""
    low = min(s[1] for s in segs if s[1])
    return low & ~0x1FFFFFFF


def decode_ptr(value, base):
    """Extracted images keep the cache's rebase encoding: low 32 bits are the offset from the cache base."""
    return (value & 0xFFFFFFFF) + base


def parse_subsystems(data, segs, syms, base):
    """Return [(subsystem, start, end, [(msgh_id, stub_addr, stub_name, argc, descr, max_reply)])]."""
    result = []
    names = {}
    for addr, ns in syms.items():
        for n in ns:
            if n.endswith("_subsystem"):
                names[n] = addr
    if not names:
        raise ToolError("no *_subsystem symbols in the image")
    stubs = {}
    for addr, ns in syms.items():
        for n in ns:
            if n.startswith("__X"):
                stubs.setdefault(addr, []).append(n)
    for name, va in sorted(names.items(), key=lambda x: x[1]):
        off = va_to_off(segs, va)
        if off is None:
            raise ToolError(f"{name}: address {va:#x} is not mapped")
        _server, start, end, _maxsize, _pad, _reserved = struct.unpack_from("<QIIIIQ", data, off)
        if not 0 < start < end <= start + 4096:
            raise ToolError(f"{name}: implausible id range {start}..{end}")
        routines = []
        for i in range(end - start):
            _impl, stub, argc, descr, _arg_descr, max_reply, _ = struct.unpack_from(
                "<QQIIQII", data, off + SUBSYSTEM_HEADER + ROUTINE_SIZE * i)
            if not stub:
                continue
            addr = decode_ptr(stub, base)
            cands = stubs.get(addr)
            if not cands or len(cands) != 1:
                raise ToolError(
                    f"{name} id {start + i}: stub {stub:#x} decodes to {addr:#x}, "
                    f"which is not exactly one __X local symbol (wrong cache base?)")
            routines.append((start + i, addr, cands[0], argc, descr, max_reply))
        result.append((name.lstrip("_"), start, end, routines))
    return result


# --- Stub request-size decoder ----------------------------------------------
#
# MIG server stubs start with (rdi = request, rsi = reply):
#   cmp dword ptr [rdi], 0      ; msgh_bits
#   js complex_path / jns simple_path
# and each path checks `msgh_size` (offset 4) and branches to a block that
# stores MIG_BAD_ARGUMENTS (0xfffffed0) on failure. Only the forms below are
# recognized; anything else is reported as unknown.

INSN = re.compile(r"^\s*([0-9a-f]+):\s+((?:[0-9a-f]{2}\s)+)\s*\t(\S+)(?:\t(.*))?$")
LABEL = re.compile(r"^([0-9a-f]+) <(\S+)>:$")
MEM = re.compile(r"^dword ptr \[(\w+)(?: ([+-]) (0x[0-9a-f]+))?\]$")
LEA = re.compile(r"^(\w+), \[(\w+) - (0x[0-9a-f]+)\]$")

_CANON = {}
for _legacy in ("ax", "bx", "cx", "dx"):
    for _name in ("r" + _legacy, "e" + _legacy):
        _CANON[_name] = _legacy
for _legacy in ("si", "di", "bp", "sp"):
    for _name in ("r" + _legacy, "e" + _legacy):
        _CANON[_name] = _legacy
for _n in range(8, 16):
    for _suffix in ("", "d"):
        _CANON[f"r{_n}{_suffix}"] = f"r{_n}"


def canon(reg):
    return _CANON.get(reg, reg)


def parse_objdump(text):
    """Return {function: [(addr, mnemonic, operands)]} from llvm-objdump Intel output."""
    funcs, cur = {}, None
    for line in text.splitlines():
        m = LABEL.match(line)
        if m:
            cur = funcs.setdefault(m.group(2), [])
            continue
        m = INSN.match(line)
        if m and cur is not None:
            ops = re.sub(r"\s*##.*$", "", m.group(4) or "").strip()
            cur.append((int(m.group(1), 16), m.group(3), ops))
    return funcs


def find_objdump():
    """LLVM's objdump: the Command Line Tools', else one on PATH that says it is LLVM's."""
    if CLT_OBJDUMP.exists():
        return str(CLT_OBJDUMP)
    found = shutil.which("objdump")
    if found is None:
        raise ToolError(f"no llvm-objdump: {CLT_OBJDUMP} is absent and there is no objdump on PATH")
    if "LLVM" not in subprocess.run([found, "--version"], capture_output=True, text=True).stdout:
        raise ToolError(f"no llvm-objdump: {CLT_OBJDUMP} is absent and {found} is not LLVM's")
    return found


def disassemble(objdump, image, names):
    proc = subprocess.run(
        [objdump, "-d", "--x86-asm-syntax=intel", "--disassemble-symbols=" + ",".join(names), str(image)],
        capture_output=True, text=True)
    funcs = parse_objdump(proc.stdout)
    missing = [n for n in names if not funcs.get(n)]
    if missing:
        raise ToolError(f"objdump produced no code for {len(missing)} stubs, e.g. {missing[:3]}")
    return funcs


def _int(text):
    return int(text, 0)


def _mem_off(op, aliases):
    """Offset of `dword ptr [alias(+off)]`, or None if op is something else."""
    m = MEM.match(op)
    if not m or canon(m.group(1)) not in aliases:
        return None
    if m.group(2) is None:
        return 0
    off = _int(m.group(3))
    return off if m.group(2) == "+" else -off


def _target(ops):
    tok = ops.split()[0] if ops else ""
    try:
        return int(tok, 16)
    except ValueError:
        return None


def _is_error_block(insns, index, addr, bad_regs=frozenset()):
    """True if the block at addr stores MIG_BAD_ARGUMENTS (an immediate, or a register known to hold it)."""
    i = index.get(addr)
    if i is None:
        return False
    for _, mn, ops in insns[i:i + 4]:
        if mn in ("cmp", "test", "call", "ret") or mn.startswith("j"):
            return False
        if mn != "mov":
            continue
        if re.search(r"(?:,|^)\s*(0xfffffed0|-0x130)$", ops):
            return True
        if canon(ops.rpartition(", ")[2]) in bad_regs and "ptr" in ops.partition(", ")[0]:
            return True
    return False


def track_bad_args(bad_regs, mn, ops):
    """Update the set of registers holding MIG_BAD_ARGUMENTS after one instruction."""
    if mn in ("cmp", "test") or mn.startswith("j"):
        return
    dst, _, src = ops.partition(", ")
    if "ptr" in dst or "[" in dst:
        return
    if mn == "mov" and src in ("0xfffffed0", "-0x130"):
        bad_regs.add(canon(dst))
    else:
        bad_regs.discard(canon(dst))


class Scan:
    """Register state while walking a stub: aliases of the request, msgh_size copies, bad-args holders."""

    def __init__(self):
        self.aliases = {"di"}
        self.bad = set()        # registers holding MIG_BAD_ARGUMENTS
        self.size_regs = set()  # registers holding msgh_size
        self.lea_regs = {}      # register -> N, holding msgh_size - N

    def copy(self):
        c = Scan()
        c.aliases, c.bad = set(self.aliases), set(self.bad)
        c.size_regs, c.lea_regs = set(self.size_regs), dict(self.lea_regs)
        return c

    def check(self, insns, index, k):
        """If insns[k] is a recognized msgh_size check, return (kind, min_size, max_size|None); else None."""
        _, mn, ops = insns[k]
        if mn != "cmp" or k + 1 >= len(insns):
            return None
        jmn, jops = insns[k + 1][1], insns[k + 1][2]
        lhs, _, rhs = ops.partition(", ")
        if not re.fullmatch(r"-?(0x[0-9a-f]+|\d+)", rhs):
            return None
        if _mem_off(lhs, self.aliases) == 4 and jmn == "mov" and k + 2 < len(insns):
            # Branch-free form: `cmp [rdi+4], N; mov eax, MIG_BAD_ARGUMENTS; cmove eax, zero`.
            dst, _, src = jops.partition(", ")
            if src in ("0xfffffed0", "-0x130") and insns[k + 2][1] in ("cmove", "cmovz") and \
                    insns[k + 2][2].startswith(dst + ", "):
                return ("fixed", _int(rhs), _int(rhs))
        fails = _is_error_block(insns, index, _target(jops), self.bad)
        if _mem_off(lhs, self.aliases) == 4:
            return ("fixed", _int(rhs), _int(rhs)) if jmn == "jne" and fails else None
        if canon(lhs) in self.lea_regs:  # size - N > M is an error: N <= size <= N + M
            least = self.lea_regs[canon(lhs)]
            return ("variable", least, least + _int(rhs)) if jmn == "ja" and fails else None
        if canon(lhs) in self.size_regs:  # size < N is an error: no upper bound here
            return ("variable", _int(rhs), None) if jmn == "jb" and fails else None
        return None

    def step(self, mn, ops):
        track_bad_args(self.bad, mn, ops)
        if mn == "call" and "chkstk" in ops:  # stack probe for big frames: keeps argument registers
            return
        if mn == "call":  # other calls clobber the caller-saved registers
            gone = {"ax", "cx", "dx", "si", "di", "r8", "r9", "r10", "r11"}
            self.aliases -= gone
            self.bad -= gone
            self.size_regs -= gone
            self.lea_regs = {r: n for r, n in self.lea_regs.items() if r not in gone}
            return
        if mn in ("cmp", "test") or mn.startswith("j"):
            return
        dst, _, src = ops.partition(", ")
        if mn == "mov":
            if canon(src) in self.aliases and dst.startswith("r") and "[" not in dst:
                self.aliases.add(canon(dst))
                return
            if _mem_off(src, self.aliases) == 4 and dst[:1] in "er":
                self.size_regs.add(canon(dst))
                self.lea_regs.pop(canon(dst), None)
                return
        if mn == "lea":
            m = LEA.match(ops)
            if m and canon(m.group(2)) in self.size_regs:
                self.lea_regs[canon(m.group(1))] = _int(m.group(3))
                self.size_regs.discard(canon(m.group(1)))
                return
        self.size_regs.discard(canon(dst))
        self.lea_regs.pop(canon(dst), None)
        self.aliases.discard(canon(dst))


def scan_path(insns, index, start, state):
    """Scan one path of a stub. Return (kind, min_size, max_size|None) or None if no recognized size check."""
    state = state.copy()
    i = index[start]
    for k in range(i, min(len(insns), i + 18)):
        mn = insns[k][1]
        if mn in ("call", "ret", "jmp", "ud2"):
            return None
        found = state.check(insns, index, k)
        if found:
            return found
        state.step(mn, insns[k][2])
    return None


def decode_stub(insns):
    """Return (min_size|None, kind, complex|None, max_size|None) for one stub's instructions."""
    index = {a: n for n, (a, _, _) in enumerate(insns)}
    state = Scan()
    pre = None  # a size check made before the msgh_bits test
    for k, (addr, mn, ops) in enumerate(insns[:40]):
        if mn in ("ret", "jmp"):
            break
        lhs, _, rhs = ops.partition(", ")
        if mn == "cmp" and _mem_off(lhs, state.aliases) == 0 and rhs == "0x0" and k + 2 < len(insns):
            jmn, jops = insns[k + 1][1], insns[k + 1][2]
            target = _target(jops)
            if jmn not in ("js", "jns") or target not in index:
                break
            fall = insns[k + 2][0]
            complex_start, simple_start = (target, fall) if jmn == "js" else (fall, target)
            if pre:
                # The size check came first: the path that goes straight to the error block is the impossible one.
                dead = [c for c, a in (("yes", complex_start), ("no", simple_start))
                        if _is_error_block(insns, index, a, state.bad)]
                if len(dead) == 1:
                    return pre[1], pre[0], "no" if dead[0] == "yes" else "yes", pre[2]
                break
            found = {"yes": scan_path(insns, index, complex_start, state),
                     "no": scan_path(insns, index, simple_start, state)}
            hits = {c: r for c, r in found.items() if r}
            if len(hits) == 1:
                (c, (kind, size, most)), = hits.items()
                return size, kind, c, most
            break
        found = state.check(insns, index, k)
        if found and pre is None:
            pre = found
        state.step(mn, ops)
    return None, "unknown", None, None


# --- Table generation --------------------------------------------------------

def build_rows(subsystems, funcs):
    rows = []
    for name, start, _end, routines in subsystems:
        for msgh_id, _addr, stub, argc, descr, max_reply in routines:
            size, kind, cplx, most = decode_stub(funcs[stub])
            rows.append((start, name, msgh_id, [
                name, str(msgh_id), str(msgh_id + 100), stub[3:], str(argc), str(descr),
                str(max_reply), "" if size is None else str(size), "" if most is None else str(most),
                kind, cplx or ""]))
    rows.sort(key=lambda r: (r[0], r[1], r[2]))
    return [r[3] for r in rows]


def render(rows):
    head = [
        f"# Big Sur {BUILD} WindowServer MIG message table, read from SkyLight's *_subsystem tables.",
        "# Generated by harness/tools/skylight-mig-table.py from the pinned shared cache; do not edit by hand.",
        "# msgh_id/reply_id: request and reply message ids. routine: server stub __X<routine>.",
        "# argc, descr_count, max_reply_size: from the routine descriptor (max_reply_size in bytes).",
        "# min_request_size: msgh_size the stub accepts (exact if fixed, lower bound if variable), bytes,",
        "#   excluding the trailer; empty when request_size_kind is unknown (stub shape not recognized).",
        "# max_request_size: the largest msgh_size the stub accepts: equal to min_request_size if fixed, the upper",
        "#   bound of the stub's `size - N > M` check if variable; empty when no such bound was recognized.",
        "# request_complex: stub only accepts a complex (descriptor) message (yes) or a simple one (no).",
        "\t".join(COLUMNS),
    ]
    return "\n".join(head + ["\t".join(r) for r in rows]) + "\n"


def summarize(rows):
    per, kinds = {}, {}
    for r in rows:
        per[r[0]] = per.get(r[0], 0) + 1
        kinds[r[9]] = kinds.get(r[9], 0) + 1
    for name, n in per.items():
        print(f"  {name}: {n}", file=sys.stderr)
    print(f"total {len(rows)}: " + ", ".join(f"{k} {v}" for k, v in sorted(kinds.items())), file=sys.stderr)
    variable = [r for r in rows if r[9] == "variable"]
    print(f"variable-size stubs with a decoded maximum: {sum(1 for r in variable if r[8])} of {len(variable)}",
          file=sys.stderr)
    unbounded = [r[3] for r in variable if not r[8]]
    if unbounded:
        print("variable without a maximum: " + ", ".join(unbounded[:12]) + (" ..." if len(unbounded) > 12 else ""),
              file=sys.stderr)
    unknown = [r[3] for r in rows if r[9] == "unknown"]
    if unknown:
        print("unknown: " + ", ".join(unknown[:12]) + (" ..." if len(unknown) > 12 else ""), file=sys.stderr)


# The subsystems served to us, in the order the Rust table lists them. The two callback subsystems
# (CGYEventTap, CGYSpinControl) are requests that WindowServer sends to a client, so they are not in it.
RUST_SUBSYSTEMS = {
    "CGXCGXRendezvous_subsystem": "Rendezvous",
    "CGXCGXServices_subsystem": "Services",
    "CGXCGXWindowServer_subsystem": "WindowServer",
    "WSXServicesRelocated_subsystem": "ServicesRelocated",
    "WSXServerRelocated_subsystem": "ServerRelocated",
}
DEFAULT_TSV = ROOT / "config/skylight-mig/20G1443.tsv"


def read_tsv(path):
    rows = []
    for line in Path(path).read_text().splitlines():
        if line.startswith("#") or line.startswith("subsystem\t") or not line:
            continue
        rows.append(dict(zip(COLUMNS, line.split("\t"))))
    return rows


def render_rust(rows):
    """The Rust routine table for the request subsystems, sorted by message id."""
    served = sorted((r for r in rows if r["subsystem"] in RUST_SUBSYSTEMS), key=lambda r: int(r["msgh_id"]))
    ids = [int(r["msgh_id"]) for r in served]
    if len(set(ids)) != len(ids):
        raise ToolError("message ids of the request subsystems are not unique")
    used_sizes = sorted({"Fixed" if r["request_size_kind"] == "fixed" else
                         ("Between" if r.get("max_request_size") else "AtLeast") if r["request_size_kind"] == "variable"
                         else "Unknown" for r in served})
    lines = [
        "// @generated by harness/tools/skylight-mig-table.py --rust from config/skylight-mig/20G1443.tsv.",
        "// Do not edit by hand: change the generator or the TSV and run it again.",
        "// Big Sur " + BUILD + " WindowServer's request routines, by message id: its MIG server stubs' names and",
        "// the request size and complexity each stub accepts. `Unknown` marks a stub the generator could not decode.",
        "",
        "#![cfg_attr(rustfmt, rustfmt::skip)]",
        "",
        "use crate::routine::RequestSize::{" + ", ".join(used_sizes) + "};",
        "use crate::routine::Subsystem::{Rendezvous, ServerRelocated, Services, ServicesRelocated, WindowServer};",
        "use crate::routine::Routine;",
        "use sugarplum_models::MessageId;",
        "",
        "/// Every routine, sorted by message id.",
        f"pub static ROUTINES: [Routine; {len(served)}] = [",
    ]
    for r in served:
        most = r.get("max_request_size", "")
        variable = f"Between({r['min_request_size']}, {most})" if most else f"AtLeast({r['min_request_size']})"
        size = {"fixed": f"Fixed({r['min_request_size']})", "variable": variable}.get(
            r["request_size_kind"], "Unknown")
        cplx = {"yes": "Some(true)", "no": "Some(false)"}.get(r["request_complex"], "None")
        lines.append(
            f"    Routine {{ subsystem: {RUST_SUBSYSTEMS[r['subsystem']]}, id: MessageId({r['msgh_id']}), "
            f"name: \"{r['routine']}\", size: {size}, complex: {cplx} }},")
    lines.append("];")
    return "\n".join(lines) + "\n"


def generate(args, tmp, objdump):
    if args.image:
        image = Path(args.image)
        base = None
    else:
        cache = Path(args.cache)
        base = verify_cache(cache)
        image = extract_image(cache, tmp)
    data = image.read_bytes()
    segs = parse_segments(data)
    if base is None:
        base = derive_base(segs)
    syms = nm_symbols(image)
    subsystems = parse_subsystems(data, segs, syms, base)
    names = sorted({s[2] for sub in subsystems for s in sub[3]})
    funcs = disassemble(objdump, image, names)
    rows = build_rows(subsystems, funcs)
    ids = [(r[1]) for r in rows]
    if len(set((r[0], r[1]) for r in rows)) != len(rows) or len({r[3] for r in rows}) != len(rows):
        raise ToolError("duplicate subsystem/id or routine in the table")
    del ids
    summarize(rows)
    return render(rows)


# --- Self-test ---------------------------------------------------------------

def _fake_image():
    """A tiny Mach-O with one subsystem (ids 10..13, id 12 empty) using rebase-encoded pointers."""
    base, text_va = 0x7FFF20000000, 0x7FFF20001000
    seg = struct.pack("<II16sQQQQiiII", 0x19, 72, b"__DATA", text_va, 0x1000, 0x200, 0x1000, 3, 3, 0, 0)
    header = struct.pack("<IIIIIIII", 0xFEEDFACF, 0x01000007, 3, 6, 1, len(seg), 0, 0)
    blob = bytearray(0x200 + 0x1000)
    blob[0:len(header) + len(seg)] = header + seg
    sub = 0x200
    struct.pack_into("<QIIIIQ", blob, sub, 0, 10, 14, 0x100, 0, 0)

    def enc(addr):  # cache-style rebase encoding: high bits are metadata, low 32 the offset
        return 0x0A00000000000000 | (addr - base)
    stubs = {10: 0x7FFF20002000, 11: 0x7FFF20002100, 13: 0x7FFF20002200}
    for i in range(4):
        slot = sub + SUBSYSTEM_HEADER + ROUTINE_SIZE * i
        if 10 + i in stubs:
            struct.pack_into("<QQIIQII", blob, slot, enc(0x7FFF20003000), enc(stubs[10 + i]), 3 + i, i, 0, 0x30 + i, 0)
    syms = {text_va + 0: ["__Fake_subsystem"]}
    syms[stubs[10]], syms[stubs[11]], syms[stubs[13]] = ["__XAlpha"], ["__XBeta"], ["__XGamma"]
    return bytes(blob), syms, base, text_va


SELFTEST_ASM = """\
0000000000001000 <__XFixed>:
1000: 55                       \tpush\trbp
1001: 83 3f 00                 \tcmp\tdword ptr [rdi], 0x0
1004: 78 20                    \tjs\t0x1030 <__XFixed+0x30>
1006: 83 7f 04 18              \tcmp\tdword ptr [rdi + 0x4], 0x18
100a: 75 10                    \tjne\t0x1020 <__XFixed+0x20>
100c: c3                       \tret
1020: c7 43 20 d0 fe ff ff     \tmov\tdword ptr [rbx + 0x20], 0xfffffed0
1027: c3                       \tret
1030: c7 43 20 d0 fe ff ff     \tmov\tdword ptr [rbx + 0x20], 0xfffffed0
1037: c3                       \tret
0000000000002000 <__XComplexRange>:
2000: 55                       \tpush\trbp
2001: 83 3f 00                 \tcmp\tdword ptr [rdi], 0x0
2004: 78 10                    \tjs\t0x2020 <__XComplexRange+0x20>
2006: b9 d0 fe ff ff           \tmov\tecx, 0xfffffed0
200b: c3                       \tret
2020: 48 89 fb                 \tmov\trbx, rdi
2023: 8b 47 04                 \tmov\teax, dword ptr [rdi + 0x4]
2026: 8d 50 bc                 \tlea\tedx, [rax - 0x44]
2029: 81 fa 00 04 00 00        \tcmp\tedx, 0x400
202f: 77 d5                    \tja\t0x2006 <__XComplexRange+0x6>
2031: c3                       \tret
0000000000003000 <__XUnknown>:
3000: 83 3f 00                 \tcmp\tdword ptr [rdi], 0x0
3003: 78 10                    \tjs\t0x3020 <__XUnknown+0x20>
3005: 8b 57 08                 \tmov\tedx, dword ptr [rdi + 0x8]
3008: 48 81 fa 00 01 00 00     \tcmp\trdx, 0x100
300f: c3                       \tret
3020: c3                       \tret
0000000000004000 <__XAliasJns>:
4000: 55                       \tpush\trbp
4003: 83 3f 00                 \tcmp\tdword ptr [rdi], 0x0
4006: 79 10                    \tjns\t0x4020 <__XAliasJns+0x20>
4008: 49 89 fe                 \tmov\tr14, rdi
400b: 41 83 7e 04 20           \tcmp\tdword ptr [r14 + 0x4], 0x20
4010: 75 25                    \tjne\t0x4037 <__XAliasJns+0x37>
4012: c3                       \tret
4020: c3                       \tret
4037: b9 d0 fe ff ff           \tmov\tecx, 0xfffffed0
403c: c3                       \tret
0000000000005000 <__XPreRange>:
5000: e8 00 00 00 00           \tcall\t0x6000 <___chkstk_darwin>
5005: 49 89 fe                 \tmov\tr14, rdi
5008: 8b 47 04                 \tmov\teax, dword ptr [rdi + 0x4]
500b: 8d 48 d4                 \tlea\tecx, [rax - 0x2c]
500e: 81 f9 80 00 00 00        \tcmp\tecx, 0x80
5014: 0f 87 20 00 00 00        \tja\t0x503a <__XPreRange+0x3a>
501a: 83 3f 00                 \tcmp\tdword ptr [rdi], 0x0
501d: 78 1b                    \tjs\t0x503a <__XPreRange+0x3a>
501f: c3                       \tret
503a: c7 46 20 d0 fe ff ff     \tmov\tdword ptr [rsi + 0x20], 0xfffffed0
5041: c3                       \tret
0000000000006000 <__XBranchFree>:
6000: 55                       \tpush\trbp
6001: 83 3f 00                 \tcmp\tdword ptr [rdi], 0x0
6004: 78 16                    \tjs\t0x601c <__XBranchFree+0x1c>
6006: 31 c9                    \txor\tecx, ecx
6008: 83 7f 04 18              \tcmp\tdword ptr [rdi + 0x4], 0x18
600c: b8 d0 fe ff ff           \tmov\teax, 0xfffffed0
6011: 0f 44 c1                 \tcmove\teax, ecx
6014: eb 05                    \tjmp\t0x601b <__XBranchFree+0x1b>
601c: b8 d0 fe ff ff           \tmov\teax, 0xfffffed0
6021: 89 46 20                 \tmov\tdword ptr [rsi + 0x20], eax
6024: c3                       \tret
"""


def self_test():
    failures = []

    def expect(label, got, want):
        if got != want:
            failures.append(f"{label}: got {got!r}, want {want!r}")

    data, syms, base, _ = _fake_image()
    segs = parse_segments(data)
    subs = parse_subsystems(data, segs, syms, base)
    expect("subsystem count", len(subs), 1)
    name, start, end, routines = subs[0]
    expect("subsystem name", (name, start, end), ("Fake_subsystem", 10, 14))
    expect("live ids", [r[0] for r in routines], [10, 11, 13])
    expect("stub names", [r[2] for r in routines], ["__XAlpha", "__XBeta", "__XGamma"])
    expect("argc/descr/reply", routines[2][3:], (6, 3, 0x33))
    expect("derive_base", derive_base(segs), base)
    broken = dict(syms)
    del broken[0x7FFF20002100]
    try:
        parse_subsystems(data, segs, broken, base)
        failures.append("missing stub symbol was not rejected")
    except ToolError:
        pass
    try:
        parse_subsystems(data, segs, syms, base + 0x1000)
        failures.append("wrong base was not rejected")
    except ToolError:
        pass

    funcs = parse_objdump(SELFTEST_ASM)
    expect("fixed", decode_stub(funcs["__XFixed"]), (0x18, "fixed", "no", 0x18))
    expect("complex range", decode_stub(funcs["__XComplexRange"]), (0x44, "variable", "yes", 0x444))
    expect("unrecognized", decode_stub(funcs["__XUnknown"]), (None, "unknown", None, None))
    expect("alias + jns", decode_stub(funcs["__XAliasJns"]), (0x20, "fixed", "yes", 0x20))
    expect("size check before bits test", decode_stub(funcs["__XPreRange"]), (0x2C, "variable", "no", 0xAC))
    expect("branch-free fixed size", decode_stub(funcs["__XBranchFree"]), (0x18, "fixed", "no", 0x18))
    rows = build_rows([("Fake_subsystem", 10, 14, [(11, 0, "__XFixed", 1, 0, 8)])], funcs)
    expect("row", rows[0], ["Fake_subsystem", "11", "111", "Fixed", "1", "0", "8", "24", "24", "fixed", "no"])
    tsv_rows = [
        dict(zip(COLUMNS, "CGXCGXWindowServer_subsystem 29800 29900 NewConnectionPort 8 0 52 68 1092 variable yes".split())),
        dict(zip(COLUMNS, "CGXCGXRendezvous_subsystem 29010 29110 GetSessionPort 2 0 40 24 24 fixed no".split())),
        dict(zip(COLUMNS, "CGYCGYEventTap_subsystem 1 101 PostEventTapData 6 0 36 48 48 variable no".split())),
        dict(zip(COLUMNS, ["CGXCGXServices_subsystem", "29244", "29344", "SessionQueueBarrier", "2", "0", "36", "", "", "unknown", ""])),
    ]
    rust = render_rust(tsv_rows)
    expect("rust table", [l.strip() for l in rust.splitlines() if "Routine {" in l and "name:" in l], [
        'Routine { subsystem: Rendezvous, id: MessageId(29010), name: "GetSessionPort", size: Fixed(24), complex: Some(false) },',
        'Routine { subsystem: Services, id: MessageId(29244), name: "SessionQueueBarrier", size: Unknown, complex: None },',
        'Routine { subsystem: WindowServer, id: MessageId(29800), name: "NewConnectionPort", size: Between(68, 1092), complex: Some(true) },',
    ])
    expect("rust table length", "[Routine; 3]" in rust, True)
    if failures:
        print("self-test FAILED:\n  " + "\n  ".join(failures), file=sys.stderr)
        return 1
    print("self-test ok", file=sys.stderr)
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--cache", default=str(DEFAULT_CACHE), help="Big Sur 20G1443 dyld_shared_cache_x86_64")
    ap.add_argument("--image", help="an already extracted SkyLight image (skips the cache)")
    ap.add_argument("-o", "--output", help="write the TSV here (default: stdout)")
    ap.add_argument("--check", metavar="TSV", help="regenerate and fail with a diff if TSV differs")
    ap.add_argument("--self-test", action="store_true", help="offline test with synthetic data")
    ap.add_argument("--tsv", default=str(DEFAULT_TSV), help="the checked-in table --rust and --check-rust read")
    ap.add_argument("--rust", metavar="OUT.rs", help="write the Rust routine table rendered from the TSV")
    ap.add_argument("--check-rust", metavar="OUT.rs", help="fail with a diff if OUT.rs is not the rendered TSV")
    args = ap.parse_args()
    if args.self_test:
        return self_test()
    if args.rust or args.check_rust:
        text = render_rust(read_tsv(args.tsv))
        if args.rust:
            Path(args.rust).write_text(text)
            return 0
        want = Path(args.check_rust).read_text()
        if text != want:
            sys.stdout.writelines(difflib.unified_diff(
                want.splitlines(True), text.splitlines(True), args.check_rust, "rendered"))
            return 1
        print(f"{args.check_rust} is up to date", file=sys.stderr)
        return 0
    if not args.image and not Path(args.cache).exists():
        if args.check:
            print(f"skip: {args.cache} is absent (media is not in git); not checking {args.check}", file=sys.stderr)
            return 0
        raise ToolError(f"cache not found: {args.cache}")
    for tool in ("nm",) + (() if args.image else ("ipsw",)):
        if not shutil.which(tool):
            raise ToolError(f"{tool} not found on PATH")
    objdump = find_objdump()
    with tempfile.TemporaryDirectory(prefix="skylight-mig-") as tmp:
        text = generate(args, tmp, objdump)
    if args.check:
        want = Path(args.check).read_text()
        if text != want:
            sys.stdout.writelines(difflib.unified_diff(
                want.splitlines(True), text.splitlines(True), args.check, "regenerated"))
            return 1
        print(f"{args.check} is up to date", file=sys.stderr)
    elif args.output:
        Path(args.output).parent.mkdir(parents=True, exist_ok=True)
        Path(args.output).write_text(text)
    else:
        sys.stdout.write(text)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except ToolError as e:
        print(f"error: {e}", file=sys.stderr)
        sys.exit(2)
