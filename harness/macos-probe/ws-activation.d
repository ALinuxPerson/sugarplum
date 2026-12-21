/*
 * ws-activation.d: read-only DTrace pid probes on WindowServer's SkyLight for the activation, front
 * process and key focus audit (docs/bigsur-reference-audit.md section 3, rows A-3 to A-5). Used by
 * `scenario.sh --ws-dtrace`, which replaces `pid$target` with WindowServer's pid, runs this as root
 * (SIP must allow it) and writes <out>/ws-dtrace.txt.
 *
 * Output: one line per event, `<wall ms> <function> <fields>`; the wall clock is the same as
 * scenario.sh's step log (`walltimestamp/1000000`). A ProcessSerialNumber passed by value is one
 * 64-bit register, printed as psn=hi:lo (hi = low 32 bits, lo = high 32 bits, as in the probe's
 * `apps --detail`). The C++ names carry the demangled signature, so they are matched by wildcard.
 * First line: `<ms> begin` (scenario.sh waits for it).
 */
#pragma D option quiet
#pragma D option switchrate=10hz

BEGIN { printf("%d begin\n", walltimestamp / 1000000); }

/* ---- activation decision ---- */
pid$target:SkyLight:_lmdownForActivation*:entry
{
    self->lm_out1 = arg2;
    self->lm_out2 = arg3;
    printf("%d _lmdownForActivation entry psn=%d:%d event=0x%x out1=0x%x out2=0x%x flag=%d\n",
        walltimestamp / 1000000, (uint32_t)arg0, (uint32_t)(arg0 >> 32), arg1, arg2, arg3, arg4 & 0xff);
    ustack(10);
}

pid$target:SkyLight:_lmdownForActivation*:return
/self->lm_out1 != 0 || self->lm_out2 != 0/
{
    this->o1 = self->lm_out1 != 0 ? *(uint8_t *)copyin(self->lm_out1, 1) : 0;
    this->o2 = self->lm_out2 != 0 ? *(uint8_t *)copyin(self->lm_out2, 1) : 0;
    printf("%d _lmdownForActivation return ret=0x%x out1=%d out2=%d\n",
        walltimestamp / 1000000, arg1, this->o1, this->o2);
    self->lm_out1 = 0;
    self->lm_out2 = 0;
}

pid$target:SkyLight:_lmdownForActivation*:return
/self->lm_out1 == 0 && self->lm_out2 == 0/
{
    printf("%d _lmdownForActivation return ret=0x%x\n", walltimestamp / 1000000, arg1);
}

pid$target:SkyLight:_safeFrontWithClick*:entry
{
    printf("%d _safeFrontWithClick entry psn=%d:%d a1=0x%x win=%d\n",
        walltimestamp / 1000000, (uint32_t)arg0, (uint32_t)(arg0 >> 32), arg1, arg2);
    ustack(8);
}

pid$target:SkyLight:_safeFrontWithClick*:return
{
    printf("%d _safeFrontWithClick return ret=0x%x\n", walltimestamp / 1000000, arg1);
}

/* ---- front process ---- */
pid$target:SkyLight:SetFrontProcessInternal*:entry
{
    printf("%d SetFrontProcessInternal entry a0=0x%x rec=0x%x event=0x%x flags=0x%x a4=0x%x\n",
        walltimestamp / 1000000, arg0, arg1, arg2, arg3, arg4);
    ustack(10);
}

pid$target:SkyLight:CPXSetFrontProcess:entry
{
    printf("%d CPXSetFrontProcess entry a0=0x%x a1=0x%x a2=0x%x\n", walltimestamp / 1000000, arg0, arg1, arg2);
    ustack(10);
}

pid$target:SkyLight:CPXIsProcessPermittedToBeFrontmost:return
{
    printf("%d CPXIsProcessPermittedToBeFrontmost return ret=0x%x\n", walltimestamp / 1000000, arg1);
}

pid$target:SkyLight:IsFrontable*:return
{
    printf("%d IsFrontable return ret=0x%x\n", walltimestamp / 1000000, arg1);
}

pid$target:SkyLight:SetFrontProcessRec:entry,
pid$target:SkyLight:_XSetFrontProcess:entry,
pid$target:SkyLight:_XBringNextToFront:entry,
pid$target:SkyLight:_BringNextApplicationToFrontInternal*:entry,
pid$target:SkyLight:bringNextProcessToFront:entry,
pid$target:SkyLight:PKGManagedSpaceSetFrontPSN:entry,
pid$target:SkyLight:update_front_process_for_space*:entry,
pid$target:SkyLight:WSTargetMouseDownFocusWindow:entry,
pid$target:SkyLight:managed_space_set_key_window:entry,
pid$target:SkyLight:_XSetFrontWindow:entry,
pid$target:SkyLight:WSSetFrontWindow:entry,
pid$target:SkyLight:_XOrderFrontConditionally:entry,
pid$target:SkyLight:_XModifyKeyFocus:entry,
pid$target:SkyLight:_XSetLastDeactivated:entry,
pid$target:SkyLight:CGXSendReactivate:entry,
pid$target:SkyLight:CGXPseudoActivateWindow:entry,
pid$target:SkyLight:_XSetMouseFocusWindow:entry,
pid$target:SkyLight:pkgForegroundSwitchNotifyProc:entry
{
    printf("%d %s entry a0=0x%x a1=0x%x a2=0x%x\n", walltimestamp / 1000000, probefunc, arg0, arg1, arg2);
}

pid$target:SkyLight:_windowActivationRegion*:return
{
    printf("%d _windowActivationRegion return ret=0x%x\n", walltimestamp / 1000000, arg1);
}
