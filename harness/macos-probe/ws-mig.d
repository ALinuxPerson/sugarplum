/*
 * ws-mig.d: read-only DTrace pid probes on WindowServer's SkyLight that record every MIG request it handles and the
 * reply it builds (goal 27, docs/roadmap-backlog.md): the inventory of what a server for Apple's SkyLight must answer.
 * Used by `scenario.sh --ws-dtrace-script ws-mig.d`, which replaces `pid$target` with WindowServer's pid, runs this as
 * root (SIP must allow it) and writes <out>/ws-dtrace.txt.
 *
 * Every MIG server stub in SkyLight is a local function `_X<Routine>(request, reply)` (660 of them in 20G1443, listed
 * with their message ids by harness/tools/skylight-mig-table.py). Output, one record per call:
 *   <wall ms> req <Routine> tid=<tid> id=<msgh_id> size=<msgh_size> bits=0x.. remote=0x.. local=0x..
 *   <tracemem hex dump of the request, at most 1024 bytes>
 *   <wall ms> rep <Routine> tid=<tid> id=<msgh_id> size=<msgh_size> bits=0x.. retcode=<RetCode or first body word>
 *   <tracemem hex dump of the reply, at most 1024 bytes>
 *   <wall ms> ool <Routine> tid=<tid> index=<0|1> size=<bytes>      (request only, first two descriptors)
 *   <tracemem hex dump of that out-of-line region, at most 4096 bytes>
 *   <wall ms> send tid=<tid> id=<msgh_id> size=<send size> bits=0x.. remote=0x.. local=0x.. option=0x..
 *   <tracemem hex dump of the message, at most 256 bytes>
 * `local` is the port the request arrived on in WindowServer's name space (the per-connection port after
 * _XNewConnectionPort), which is how records are grouped by client. A reply the stub did not fill (MIG_NO_REPLY, or
 * a deferred reply) shows the header as it was left.
 *   <wall ms> rool <Routine> tid=<tid> index=<0|1> size=<bytes>     (reply only, first two descriptors)
 *   <tracemem hex dump of that out-of-line region of the reply, at most 8192 bytes>
 * `send` is every mach_msg() WindowServer makes with MACH_SEND_MSG: the MIG replies again (id = request id + 100) and
 * what the server sends unasked (notifications, event wakeups, requests to other services). Tell them apart by id.
 * A call whose stub leaves by a tail jump has a `req` record and no `rep`. A dump stops at the stated maximum without
 * a marker: compare its length with `size=`.
 * First line: `<ms> begin` (scenario.sh waits for it).
 */
#pragma D option quiet
#pragma D option switchrate=20hz
#pragma D option bufsize=64m
#pragma D option dynvarsize=16m

BEGIN
{
    printf("%d begin\n", walltimestamp / 1000000);
}

/* No predicate: the return probe never fires for some stubs (SetProcessNotifyInterests, AppShowHideOp leave by a
 * tail jump), and waiting for it would skip the next request on the thread. Such a call has a req and no rep. */
pid$target:SkyLight:_X*:entry
{
    self->req = arg0;
    self->rep = arg1;
    this->size = *(uint32_t *)copyin(arg0 + 4, 4);
    this->n = this->size > 1024 ? 1024 : this->size;
    printf("%d req %s tid=%d id=%d size=%d bits=0x%x remote=0x%x local=0x%x\n", walltimestamp / 1000000, probefunc, tid,
        *(uint32_t *)copyin(arg0 + 20, 4), this->size, *(uint32_t *)copyin(arg0, 4), *(uint32_t *)copyin(arg0 + 8, 4),
        *(uint32_t *)copyin(arg0 + 12, 4));
    tracemem(copyin(arg0, this->n), 1024, this->n);
    printf("\n");
}

/* Out-of-line regions of a complex request: descriptor 0 at offset 28, descriptor 1 after it (a port descriptor is
 * 12 bytes, an out-of-line one 16). Type is the byte at +11 (1 = out-of-line), address the u64 at +0, size the u32 at +12. */
pid$target:SkyLight:_X*:entry
/self->req == arg0 && (*(uint32_t *)copyin(arg0, 4) & 0x80000000) && *(uint32_t *)copyin(arg0 + 24, 4) >= 1 &&
    *(uint8_t *)copyin(arg0 + 28 + 11, 1) == 1 && *(uint32_t *)copyin(arg0 + 28 + 12, 4) > 0/
{
    this->osize = *(uint32_t *)copyin(arg0 + 28 + 12, 4);
    this->on = this->osize > 4096 ? 4096 : this->osize;
    printf("%d ool %s tid=%d index=0 size=%d\n", walltimestamp / 1000000, probefunc, tid, this->osize);
    tracemem(copyin(*(uint64_t *)copyin(arg0 + 28, 8), this->on), 4096, this->on);
    printf("\n");
}

pid$target:SkyLight:_X*:entry
/self->req == arg0 && (*(uint32_t *)copyin(arg0, 4) & 0x80000000) && *(uint32_t *)copyin(arg0 + 24, 4) >= 2/
{
    this->d1 = arg0 + 28 + (*(uint8_t *)copyin(arg0 + 28 + 11, 1) == 0 ? 12 : 16);
    this->t1 = *(uint8_t *)copyin(this->d1 + 11, 1);
    this->osize = this->t1 == 1 ? *(uint32_t *)copyin(this->d1 + 12, 4) : 0;
}

pid$target:SkyLight:_X*:entry
/self->req == arg0 && (*(uint32_t *)copyin(arg0, 4) & 0x80000000) && *(uint32_t *)copyin(arg0 + 24, 4) >= 2 &&
    this->osize > 0/
{
    this->on = this->osize > 4096 ? 4096 : this->osize;
    printf("%d ool %s tid=%d index=1 size=%d\n", walltimestamp / 1000000, probefunc, tid, this->osize);
    tracemem(copyin(*(uint64_t *)copyin(this->d1, 8), this->on), 4096, this->on);
    printf("\n");
}

/* Out-of-line regions of a complex reply, read before the stub's caller sends it. Same descriptor layout as above. */
pid$target:SkyLight:_X*:return
/self->req != 0 && (*(uint32_t *)copyin(self->rep, 4) & 0x80000000) && *(uint32_t *)copyin(self->rep + 24, 4) >= 1 &&
    *(uint8_t *)copyin(self->rep + 28 + 11, 1) == 1 && *(uint32_t *)copyin(self->rep + 28 + 12, 4) > 0 &&
    *(uint64_t *)copyin(self->rep + 28, 8) != 0/
{
    this->osize = *(uint32_t *)copyin(self->rep + 28 + 12, 4);
    this->on = this->osize > 8192 ? 8192 : this->osize;
    printf("%d rool %s tid=%d index=0 size=%d\n", walltimestamp / 1000000, probefunc, tid, this->osize);
    tracemem(copyin(*(uint64_t *)copyin(self->rep + 28, 8), this->on), 8192, this->on);
    printf("\n");
}

pid$target:SkyLight:_X*:return
/self->req != 0 && (*(uint32_t *)copyin(self->rep, 4) & 0x80000000) && *(uint32_t *)copyin(self->rep + 24, 4) >= 2/
{
    this->d1 = self->rep + 28 + (*(uint8_t *)copyin(self->rep + 28 + 11, 1) == 0 ? 12 : 16);
    this->t1 = *(uint8_t *)copyin(this->d1 + 11, 1);
    this->osize = this->t1 == 1 && *(uint64_t *)copyin(this->d1, 8) != 0 ? *(uint32_t *)copyin(this->d1 + 12, 4) : 0;
}

pid$target:SkyLight:_X*:return
/self->req != 0 && (*(uint32_t *)copyin(self->rep, 4) & 0x80000000) && *(uint32_t *)copyin(self->rep + 24, 4) >= 2 &&
    this->osize > 0/
{
    this->on = this->osize > 8192 ? 8192 : this->osize;
    printf("%d rool %s tid=%d index=1 size=%d\n", walltimestamp / 1000000, probefunc, tid, this->osize);
    tracemem(copyin(*(uint64_t *)copyin(this->d1, 8), this->on), 8192, this->on);
    printf("\n");
}

pid$target:SkyLight:_X*:return
/self->req != 0/
{
    this->size = *(uint32_t *)copyin(self->rep + 4, 4);
    this->n = this->size > 1024 ? 1024 : (this->size < 36 ? 36 : this->size);
    printf("%d rep %s tid=%d id=%d size=%d bits=0x%x retcode=%d\n", walltimestamp / 1000000, probefunc, tid,
        *(uint32_t *)copyin(self->rep + 20, 4), this->size, *(uint32_t *)copyin(self->rep, 4),
        *(int32_t *)copyin(self->rep + 32, 4));
    tracemem(copyin(self->rep, this->n), 1024, this->n);
    printf("\n");
    self->req = 0;
    self->rep = 0;
}

pid$target:libsystem_kernel.dylib:mach_msg:entry
/arg1 & 1/
{
    this->n = arg2 > 256 ? 256 : (arg2 < 24 ? 24 : arg2);
    printf("%d send tid=%d id=%d size=%d bits=0x%x remote=0x%x local=0x%x option=0x%x\n", walltimestamp / 1000000, tid,
        *(uint32_t *)copyin(arg0 + 20, 4), arg2, *(uint32_t *)copyin(arg0, 4), *(uint32_t *)copyin(arg0 + 8, 4),
        *(uint32_t *)copyin(arg0 + 12, 4), arg1);
    tracemem(copyin(arg0, this->n), 256, this->n);
    printf("\n");
}
