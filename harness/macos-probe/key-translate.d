/*
 * key-translate.d: read-only DTrace pid probes on an app process for the key character audit (docs/bigsur-reference-audit.md,
 * row K-1, issue #94): does the app translate keys itself with UCKeyTranslate, and who calls it, during a dead-key sequence
 * (scenario `dead-key`) and while typing with a non-US layout (scenario `layout-key`). Used by
 * `scenario.sh --client-dtrace APPNAME --client-dtrace-script key-translate.d`, which replaces `pid$target` with the app's pid,
 * runs this as root and writes <out>/client-dtrace-<APPNAME>.txt. UCKeyTranslate and SLEventKeyboardGetUnicodeString are
 * matched in any module.
 *
 * Output: `<wall ms> <event> ...` (same clock as scenario.sh's step log).
 *   <ms> UCKeyTranslate key=<virtual key> action=<keyAction> mods=0x<modifierKeyState> kbd=<keyboardType>
 *        opts=0x<keyTranslateOptions> dead_in=<*deadKeyState>, then ustack(8)
 *   <ms> UCKeyTranslate return status=<OSStatus> len=<*actualStringLength> c0=0x<first UniChar> c1=0x<second> dead_out=<*deadKeyState>
 *        (c0 and c1 are 0 when the length does not cover them)
 *   <ms> SLEventKeyboardGetUnicodeString max=<maximum length asked for>
 * `end` prints the call counts per function and, for UCKeyTranslate, per caller stack (top 4 frames).
 * First line: `<ms> begin` (scenario.sh waits for it).
 */
#pragma D option quiet
#pragma D option switchrate=10hz

BEGIN {
    printf("%d begin\n", walltimestamp / 1000000);
}

pid$target::UCKeyTranslate:entry
{
    self->dead = arg6;
    self->len = arg8;
    self->str = arg9;
    self->dead_in = 0;
}

/* The pointers can be NULL: read them only when they are not. */
pid$target::UCKeyTranslate:entry
/arg6 != 0/
{
    self->dead_in = *(uint32_t *)copyin(arg6, 4);
}

pid$target::UCKeyTranslate:entry
{
    @calls["UCKeyTranslate"] = count();
    @callers[ustack(4)] = count();
    printf("%d UCKeyTranslate key=%d action=%d mods=0x%x kbd=%d opts=0x%x dead_in=%d\n", walltimestamp / 1000000,
        arg1 & 0xffff, arg2 & 0xffff, arg3 & 0xffffffff, arg4 & 0xffffffff, arg5 & 0xffffffff, self->dead_in);
    ustack(8);
}

pid$target::UCKeyTranslate:return
{
    self->n = 0;
    self->c0 = 0;
    self->c1 = 0;
    self->dead_out = 0;
}

pid$target::UCKeyTranslate:return
/self->len != 0/
{
    self->n = *(uint64_t *)copyin(self->len, 8);
}

pid$target::UCKeyTranslate:return
/self->n > 0 && self->str != 0/
{
    self->c0 = *(uint16_t *)copyin(self->str, 2);
}

pid$target::UCKeyTranslate:return
/self->n > 1 && self->str != 0/
{
    self->c1 = *(uint16_t *)copyin(self->str + 2, 2);
}

pid$target::UCKeyTranslate:return
/self->dead != 0/
{
    self->dead_out = *(uint32_t *)copyin(self->dead, 4);
}

pid$target::UCKeyTranslate:return
{
    printf("%d UCKeyTranslate return status=%d len=%d c0=0x%x c1=0x%x dead_out=%d\n", walltimestamp / 1000000,
        (int32_t)arg1, self->n, self->c0, self->c1, self->dead_out);
    self->dead = 0;
    self->len = 0;
    self->str = 0;
    self->dead_in = 0;
    self->n = 0;
    self->c0 = 0;
    self->c1 = 0;
    self->dead_out = 0;
}

pid$target::SLEventKeyboardGetUnicodeString:entry
{
    @calls["SLEventKeyboardGetUnicodeString"] = count();
    printf("%d SLEventKeyboardGetUnicodeString max=%d\n", walltimestamp / 1000000, arg1);
}

END {
    printf("%d end\n", walltimestamp / 1000000);
    printa("calls %s %@u\n", @calls);
    printa("UCKeyTranslate callers %@u times:%k\n", @callers);
}
