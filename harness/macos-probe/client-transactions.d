/*
 * client-transactions.d: read-only DTrace pid probes on an app process for the transaction audit (docs/bigsur-reference-audit.md,
 * row O-3): which callers commit a SkyLight transaction synchronously, and whether anything reads the transaction object
 * (CFGetTypeID, CFEqual, CFHash, CFCopyDescription) after creating it. Used by `scenario.sh --client-dtrace APPNAME`, which
 * replaces `pid$target` with the app's pid, runs this as root and writes <out>/client-dtrace-<APPNAME>.txt.
 *
 * Output: `<wall ms> <event> ...` (same clock as scenario.sh's step log). Transaction pointers come from the return value
 * of SLSTransactionCreate. A pointer is never forgotten: CFRelease does not tell whether it was the last release
 * (no retain count here) and the allocator may reuse the address for a later transaction or another object, so a line for
 * a remembered pointer can belong to an unrelated object after the first release. `release` lines mark each CFRelease.
 * First line: `<ms> begin` (scenario.sh waits for it).
 */
#pragma D option quiet
#pragma D option switchrate=10hz

BEGIN {
    printf("%d begin\n", walltimestamp / 1000000);
    printf("%d note transaction pointers are never forgotten (pointers can be reused); release lines mark CFRelease calls\n", walltimestamp / 1000000);
}

pid$target:SkyLight:SLSTransactionCreate:return
{
    txn[arg1] = 1;
    printf("%d SLSTransactionCreate return txn=0x%x\n", walltimestamp / 1000000, arg1);
}

pid$target:SkyLight:SLSTransactionCommit:entry
{
    printf("%d SLSTransactionCommit txn=0x%x sync=%d known=%d\n", walltimestamp / 1000000, arg0, arg1 & 0xff, txn[arg0]);
    ustack(6);
}

pid$target:CoreFoundation:CFGetTypeID:entry,
pid$target:CoreFoundation:CFEqual:entry,
pid$target:CoreFoundation:CFHash:entry,
pid$target:CoreFoundation:CFCopyDescription:entry
/txn[arg0]/
{
    printf("%d %s txn=0x%x\n", walltimestamp / 1000000, probefunc, arg0);
    ustack(8);
}

pid$target:CoreFoundation:CFEqual:entry
/txn[arg1]/
{
    printf("%d CFEqual arg1 txn=0x%x\n", walltimestamp / 1000000, arg1);
    ustack(8);
}

pid$target:CoreFoundation:CFRelease:entry
/txn[arg0]/
{
    printf("%d release txn=0x%x\n", walltimestamp / 1000000, arg0);
}
