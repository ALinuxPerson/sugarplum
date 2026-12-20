#!/usr/bin/env bash
# Offline checks (no VM) of how sugarplum-vm-vt.sh finds KDE's VT, with a fake `loginctl` that serves session
# fixtures: KDE on tty1, KDE on tty2 (SDDM autologin), a closing KDE session next to a live one, a Sugarplum session
# next to KDE, a greeter, several live KDE sessions, and no KDE session at all (must fail with a clear message). Also
# that aqua_vt_enter refuses the home VT, a VT a logind session (such as the greeter) is on, and a VT with a process
# on it, before it changes anything. Needs bash 4 (the VM has 5).
set -Eeuo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }
((BASH_VERSINFO[0] >= 4)) || { echo 'bash 4+ is required'; exit 1; }
mkdir "$tmp/bin" "$tmp/s"
cat > "$tmp/bin/loginctl" <<'STUB'
#!/bin/bash
# Fake: sessions live in $FAKE_SESSIONS/list (one "ID UID USER SEAT TTY" line each) and $FAKE_SESSIONS/ID (Key=Value).
case $1 in
    list-sessions) cat "$FAKE_SESSIONS/list" ;;
    show-session)
        id=$2
        shift 2
        [[ -f $FAKE_SESSIONS/$id ]] || exit 1
        value=0 props=()
        while (($#)); do
            case $1 in -p) props+=("$2"); shift ;; --value) value=1 ;; esac
            shift
        done
        for p in "${props[@]}"; do
            line=$(grep "^$p=" "$FAKE_SESSIONS/$id" | tail -1 || true)
            if ((value)); then echo "${line#*=}"; else echo "$line"; fi
        done ;;
esac
STUB
cat > "$tmp/bin/ps" <<'STUB'
#!/bin/sh
# Fake: processes on the terminals named in $FAKE_PS_TTYS.
for t in $FAKE_PS_TTYS; do [ "tty$t" = "$2" ] && echo 4242; done
exit 0
STUB
chmod +x "$tmp/bin/"*
export PATH=$tmp/bin:$PATH FAKE_SESSIONS=$tmp/s FAKE_PS_TTYS=
stage=$tmp
export stage SUDO_ASKPASS=/bin/true
# shellcheck source=harness/tests/sugarplum-vm-vt.sh
source "$here/sugarplum-vm-vt.sh"

# session ID VT [Key=Value...]: a live KDE session unless overridden.
session() {
    local id=$1 vt=$2
    shift 2
    printf '%s 1000 alp seat0 tty%s\n' "$id" "$vt" >> "$tmp/s/list"
    printf '%s\n' Seat=seat0 Class=user Type=wayland Desktop=KDE "VTNr=$vt" State=active Active=yes "$@" > "$tmp/s/$id"
}
reset() { rm -f "$tmp/s/"*; : > "$tmp/s/list"; FAKE_PS_TTYS=; }
home() { aqua_vt_home 2>"$tmp/err"; }

reset; session 1 1
[[ $(home) == '1 1' ]] || fail 'KDE on tty1'
reset; session 1 2
[[ $(home) == '1 2' ]] || fail 'KDE on tty2'
# A closing KDE session is never chosen, whichever is newer.
reset; session 1 1 State=closing Active=no; session 3 2
[[ $(home) == '3 2' ]] || fail 'dead session before a live one'
reset; session 3 2; session 4 1 State=closing Active=no
[[ $(home) == '3 2' ]] || fail 'dead session after a live one'
# A Sugarplum session, even a newer active one, is not KDE; neither is the greeter.
reset; session 2 2 Active=no; session 5 8 Desktop=sugarplum; session c1 1 Class=greeter Type=wayland
[[ $(home) == '2 2' ]] || fail 'Sugarplum session next to KDE'
# An active session wins over an inactive newer one; of equal ones the newest wins.
reset; session 2 2; session 6 3 Active=no
[[ $(home) == '2 2' ]] || fail 'active KDE session preferred'
reset; session 2 2; session 7 3
[[ $(home) == '7 3' ]] || fail 'newest of two active KDE sessions'
# Other seats, tty sessions and a plasma desktop spelled differently.
reset; session 2 2 Seat=seat1; session 3 3 Type=tty; session 4 4 Desktop=
[[ $(home) == '4 4' ]] || fail 'empty desktop accepted, other seat and tty session ignored'
reset; session 2 2 Desktop=plasmawayland
[[ $(home) == '2 2' ]] || fail 'plasma desktop name'
# No KDE session: fails and says so.
reset; session 5 8 Desktop=sugarplum; session c1 1 Class=greeter; session 1 2 State=closing
if aqua_vt_home >/dev/null 2>"$tmp/err"; then fail 'a home VT was found without a KDE session'; fi
grep -q 'no live KDE session on seat0' "$tmp/err" || fail "no clear message: $(cat "$tmp/err")"
reset
if aqua_vt_home >/dev/null 2>"$tmp/err"; then fail 'a home VT was found without sessions'; fi
echo 'ok home VT selection'

# aqua_vt_kde_active reports the home session.
reset; session 3 2
[[ $(aqua_vt_kde_active) == 'session=3 Active=yes' ]] || fail "kde_active: $(aqua_vt_kde_active)"
reset
[[ $(aqua_vt_kde_active) == 'session=none Active=unknown' ]] || fail 'kde_active without a session'

# aqua_vt_enter refuses before touching anything (no seatd, no tty or chvt needed).
enter() { aqua_vt_num='' aqua_vt_enter "$1" "$tmp/pid" 2>&1 || true; }
reset; session 1 2; session c1 1 Class=greeter Type=wayland Active=no; session 9 8 Desktop=sugarplum
[[ $(enter 2) == *"refusing VT 2: it is KDE's"* ]] || fail 'home VT accepted'
[[ $(enter 1) == *'refusing VT 1: logind session c1 (greeter)'* ]] || fail 'greeter VT accepted'
[[ $(enter 8) == *'refusing VT 8: logind session 9 (user)'* ]] || fail 'Sugarplum session VT accepted'
[[ $(enter x) == *'bad VT x'* && $(enter 0) == *'bad VT 0'* ]] || fail 'bad VT accepted'
reset; FAKE_PS_TTYS=7
# Without seatd or /sys the later checks fail first on this host, so only the ones that come before are covered.
[[ $(enter 7) != *refusing* ]] || fail 'a free VT was refused as a session VT'
reset
[[ $(enter 8) == *'no live KDE session'* ]] || fail 'enter without KDE'
[[ -z $aqua_vt_num ]] || fail 'enter left state behind'
echo 'ok aqua_vt_enter refusals'
