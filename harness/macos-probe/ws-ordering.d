/*
 * ws-ordering.d: read-only DTrace pid probes on WindowServer's SkyLight for the window ordering and transaction
 * audit (docs/bigsur-reference-audit.md section 1, rows O-1 to O-5). Used by `scenario.sh --ws-dtrace-script
 * ws-ordering.d`, which replaces `pid$target` with WindowServer's pid, runs this as root (SIP must allow it) and
 * writes <out>/ws-dtrace.txt.
 *
 * Output: one line per event, `<wall ms> <function> a0=.. a1=.. a2=.. a3=..` (hex integer argument registers, the
 * raw values: pointers, window ids and modes are not decoded); the wall clock is the same as scenario.sh's step
 * log (`walltimestamp/1000000`). ustack(6) follows start_order_window and _CGXOrderFrontConditionally, which also
 * prints its return value. First line: `<ms> begin` (scenario.sh waits for it).
 */
#pragma D option quiet
#pragma D option switchrate=10hz

BEGIN { printf("%d begin\n", walltimestamp / 1000000); }

pid$target:SkyLight:_XTransactionCommitAsync:entry,
pid$target:SkyLight:_XTransactionCommitSync:entry,
pid$target:SkyLight:_XTransactionCommitSyncWithCoalescing:entry,
pid$target:SkyLight:PKGTransactionCommit:entry,
pid$target:SkyLight:WSTransactionCommit:entry,
pid$target:SkyLight:PKGTransactionOrderWindow:entry,
pid$target:SkyLight:PKGTransactionOrderWindowGroup:entry,
pid$target:SkyLight:PKGTransactionSetWindowLevel:entry,
pid$target:SkyLight:PKGTransactionResetWindow:entry,
pid$target:SkyLight:PKGTransactionResetWindowSubLevel:entry,
pid$target:SkyLight:PKGTransactionSetWindowSubLevel:entry,
pid$target:SkyLight:PKGTransactionMoveWindowWithGroup:entry,
pid$target:SkyLight:PKGTransactionOrderSurface:entry,
pid$target:SkyLight:PKGTransactionSetWindowReleasesBackingOnOrderOut:entry,
pid$target:SkyLight:_XOrderWindow:entry,
pid$target:SkyLight:_XOrderWindowList:entry,
pid$target:SkyLight:_XOrderWindowListWithOperation:entry,
pid$target:SkyLight:_XOrderWindowListWithGroups:entry,
pid$target:SkyLight:CGXOrderWindowList:entry,
pid$target:SkyLight:CGXOrderWindowListWithOperation:entry,
pid$target:SkyLight:_XReorderWindows:entry,
pid$target:SkyLight:_XOrderSurface:entry,
pid$target:SkyLight:_XDoDeferredOrdering:entry,
pid$target:SkyLight:finish_order_windows:entry,
pid$target:SkyLight:_XOrderFrontConditionally:entry,
pid$target:SkyLight:_XSetWindowLevel:entry,
pid$target:SkyLight:_XSetWindowSubLevel:entry,
pid$target:SkyLight:_XSetWindowLevelForGroup:entry
{
    printf("%d %s a0=0x%x a1=0x%x a2=0x%x a3=0x%x\n", walltimestamp / 1000000, probefunc, arg0, arg1, arg2, arg3);
}

pid$target:SkyLight:start_order_window:entry
{
    printf("%d start_order_window a0=0x%x a1=0x%x a2=0x%x a3=0x%x\n", walltimestamp / 1000000, arg0, arg1, arg2, arg3);
    ustack(6);
}

pid$target:SkyLight:_CGXOrderFrontConditionally:entry
{
    printf("%d _CGXOrderFrontConditionally a0=0x%x a1=0x%x a2=0x%x a3=0x%x\n", walltimestamp / 1000000, arg0, arg1, arg2, arg3);
    ustack(6);
}

pid$target:SkyLight:_CGXOrderFrontConditionally:return
{
    printf("%d _CGXOrderFrontConditionally return ret=0x%x\n", walltimestamp / 1000000, arg1);
}
