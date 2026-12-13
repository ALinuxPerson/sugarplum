set pagination off
set debuginfod enabled off
python
import gdb
import struct

inferior = gdb.selected_inferior()
for thread in sorted(inferior.threads(), key=lambda t: t.num):
    thread.switch()
    print("=== Thread", thread.num, thread.ptid, "===")
    gdb.execute("info registers rip rsp rbp rax rdi rsi rdx r10 r8 r9")
    try:
        gs = int(gdb.parse_and_eval("$gs_base"))
        owner = struct.unpack("<I", inferior.read_memory(gs + 24, 4).tobytes())[0]
        print("Mach TLS owner:", hex(owner))
    except (gdb.MemoryError, gdb.error):
        pass
    try:
        addr = int(gdb.parse_and_eval("$rdi"))
        print("rdi memory:", inferior.read_memory(addr, 24).tobytes().hex())
    except gdb.MemoryError:
        pass
    bp = int(gdb.parse_and_eval("$rbp"))
    for i in range(35):
        try:
            next_bp, pc = struct.unpack("<QQ", inferior.read_memory(bp, 16).tobytes())
        except gdb.MemoryError:
            break
        print("frame", i, hex(bp), hex(pc))
        if not (bp < next_bp < bp + 0x100000 and next_bp % 8 == 0):
            break
        bp = next_bp
end
detach
