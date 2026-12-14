# Trace the pinned Big Sur Intel Finder virtual item and LinkBinding resolution.
# Source after attaching to the Finder host PID. The harness bounds the session.
set pagination off
set confirm off
set print thread-events off
set breakpoint always-inserted on
set may-call-functions off
handle SIGABRT SIGBUS SIGILL SIGPIPE SIGSEGV SIGTERM SIGUSR1 SIGUSR2 nostop noprint pass
python
import gdb
import struct

# Darling uses Linux real-time signals for its runtime.
for signal_number in range(32, 65):
    gdb.execute(f"handle SIG{signal_number} nostop noprint pass", to_string=True)

inferior = gdb.selected_inferior()
cache_base = 0x7fff20000000
cache_uuid = "189a6052c4843fd580ef60e6747735c8"
if inferior.read_memory(cache_base, 16).tobytes() != b"dyld_v1  x86_64\0":
    raise gdb.GdbError("Unexpected shared cache magic at preferred address")
if inferior.read_memory(cache_base + 88, 16).tobytes().hex() != cache_uuid:
    raise gdb.GdbError("Unexpected shared cache UUID")

def read(address, size):
    if not address or address & (1 << 63):
        return None
    try:
        return inferior.read_memory(address, size).tobytes()
    except gdb.MemoryError:
        return None

def uint(address, size=8):
    data = read(address, size)
    return int.from_bytes(data, "little") if data is not None else None

def reg(name):
    return int(gdb.newest_frame().read_register(name)) & 0xffffffffffffffff

def hx(value):
    return hex(value) if value is not None else "unreadable"

def event(name, **fields):
    thread = gdb.selected_thread()
    details = " ".join(f"{key}={hx(value)}" for key, value in fields.items())
    print(f"{name} thread={thread.num} ptid={thread.ptid} {details}")

def dump(label, address, words):
    if not address:
        return
    data = read(address, words * 8)
    raw = " ".join(hex(n) for (n,) in struct.iter_unpack("<Q", data)) if data else "unreadable"
    print(f"  {label} {address:#x}: {raw}")

def cf_class_matches(address, class_globals):
    # Mirrors the plain and non-pointer isa checks in the pinned CF accessors.
    isa = uint(address)
    if address & 1 or isa is None:
        return False
    if not isa:
        return True
    classes = {uint(global_address) for global_address in class_globals}
    if isa in classes:
        return True
    mask_pointer = uint(0x7fff80648338)
    mask = uint(mask_pointer) if mask_pointer else None
    return bool(isa & 1 and mask and (isa & mask) in classes)

def string(label, address):
    dump(label, address, 4)
    if not address or not cf_class_matches(address, (0x7fff80053ba8, 0x7fff80050838)):
        return
    flags = uint(address + 8, 1)
    if flags is None or flags & 1:  # Mutable CFString has a different layout.
        return
    # CFStringGetLength and CFStringGetCStringPtr describe these fields.
    contents = address + 0x10
    length_field = contents
    if flags & 0x60:
        contents = uint(contents)
        length_field += 8
    if contents is None:
        return
    if flags & 4:
        length = uint(contents, 1)
        contents += 1
    else:
        length = uint(length_field)
        if not (flags & 0x60):
            contents += 8
    if length is None:
        return
    width = 2 if flags & 0x10 else 1
    data = read(contents, min(length, 160) * width) if length else b""
    if data is not None:
        encoding = "utf-16-le" if width == 2 else "ascii"
        text = data.decode(encoding, errors="replace")
        suffix = " (truncated)" if length > 160 else ""
        print(f"  {label} text={text!r}{suffix}")

def url(label, address):
    dump(label, address, 8)
    if not address or not cf_class_matches(address, (0x7fff800508e8,)):
        return
    # CFURLGetString reads +0x18 for an original string and follows the
    # resource-info pointer at +0x28 for a sanitized string.
    string(label + ".original", uint(address + 0x18))
    flags = uint(address + 0x10, 4)
    if flags is not None and not flags & 0x10000:
        extra = uint(address + 0x28)
        if extra:
            string(label + ".sanitized", uint(extra + 8))

def frames():
    bp = reg("rbp")
    for number in range(24):
        data = read(bp, 16)
        if data is None:
            break
        next_bp, caller = struct.unpack("<QQ", data)
        print(f"  frame {number} rbp={bp:#x} caller={caller:#x}")
        if not (bp < next_bp < bp + 0x100000 and next_bp % 8 == 0):
            break
        bp = next_bp
    try:
        print(gdb.execute("bt 24", to_string=True).rstrip())
    except gdb.error as error:
        print(f"  gdb backtrace unavailable: {error}")

def insert_item():
    display_name = reg("rdx")
    item_url = reg("r8")
    event("LSSharedFileListInsertItemURL.call", list=reg("rdi"),
          devices_list=uint(0x7fff80a711d0), places_list=uint(0x7fff80a711d8),
          display_name=display_name, url=item_url, pc=reg("rip"))
    string("display_name", display_name)
    url("item_url", item_url)

def inserted_item():
    event("LSSharedFileListInsertItemURL.return", item=reg("rax"), pc=reg("rip"))

def constructor():
    item = reg("rdx")
    event("TFSInfo.C1", this=reg("rdi"), virtual_type=reg("rsi") & 0xff,
          item=item, caller=uint(reg("rsp")))
    dump("item", item, 6)

def fetch_icon():
    info = reg("rsi")
    bp = reg("rbp")
    display_name = uint(bp - 0x58)
    event("TFSInfo.FetchISIcon.call", this=info, effective_type=uint(info + 0x35, 1),
          item=uint(bp - 0x48), display_name=display_name, icon=uint(bp - 0x60),
          property=uint(bp - 0x68), caller=uint(bp + 8))
    string("display_name", display_name)

def icon_binding():
    event("ISIconFactory.initWithBinding.call", factory=reg("rdi"), binding=reg("rdx"))

def binding_state(name, binding, caller, **fields):
    original_url = uint(binding + 0x58)
    event(name, this=binding, flags=uint(binding + 0x50, 4), url=original_url,
          linked=uint(binding + 0x68), caller=caller, **fields)
    dump("binding", binding, 14)
    url("url", original_url)

def resolve_binding():
    binding_state("LinkBinding.resolveBinding.entry", reg("rdi"), uint(reg("rsp")))

class Tracepoint(gdb.Breakpoint):
    def __init__(self, address, callback):
        super().__init__(f"*{address:#x}", internal=True)
        self.callback = callback
        self.hits = 0

    def stop(self):
        self.hits += 1
        if self.hits <= 64:
            self.callback()
        return False

class LinkedBinding(Tracepoint):
    def stop(self):
        binding = reg("rbx")
        linked = reg("rax")
        resolved_url = reg("r14")
        self.hits += 1
        self_link = binding == linked
        if self.hits <= 64 or self_link:
            name = "LinkBinding.resolveBinding.self_link" if self_link else "LinkBinding.resolveBinding.store"
            binding_state(name, binding, uint(reg("rbp") + 8), result=linked, resolved_url=resolved_url)
            url("resolved_url", resolved_url)
        if self_link:
            frames()
        return self_link

Tracepoint(0x7fff23aea3eb, insert_item)
Tracepoint(0x7fff23aea3f0, inserted_item)
Tracepoint(0x7fff23aea5d2, insert_item)
Tracepoint(0x7fff23aea5d7, inserted_item)
Tracepoint(0x7fff23aeaa2f, insert_item)
Tracepoint(0x7fff23aeaa34, inserted_item)
Tracepoint(0x7fff23bbfd30, constructor)
Tracepoint(0x7fff23bc0008, fetch_icon)
Tracepoint(0x7fff23bbee8a, icon_binding)
Tracepoint(0x7fff209cd414, resolve_binding)
LinkedBinding(0x7fff209cd467, None)
print(f"FINDER_BINDING_TRACE_READY pid={inferior.pid} cache_uuid={cache_uuid}")
gdb.flush()
end
continue
python
if inferior.threads():
    gdb.execute("detach")
end
