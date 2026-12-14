#!/bin/sh
# Runs on the Debian VM before staging. Preserve absolute paths stored in existing Darling prefixes.
set -eu
old=$HOME/aqua4darling-work
new=$HOME/sugarplum-work

if [ -L "$old" ] && [ "$(readlink "$old")" = "$new" ] && [ -d "$new" ]; then
    exit 0
fi
if [ ! -e "$old" ] && [ ! -L "$old" ]; then
    exit 0
fi
if [ ! -d "$old" ] || [ -L "$old" ] || [ -e "$new" ] || [ -L "$new" ]; then
    echo "Cannot migrate the VM workspace with both paths in use or an unexpected old path: $old, $new" >&2
    exit 1
fi
if [ -e "$old/session/windowserver.pid" ] ||
    pgrep -u "$(id -u)" -f '(^|/)(a4d-windowserver|aqua4darling-session)([[:space:]]|$)' >/dev/null; then
    echo "Stop the existing desktop and WindowServer before migrating $old." >&2
    exit 1
fi
mv -T -- "$old" "$new"
if ! ln -sT -- "$new" "$old"; then
    mv -nT -- "$new" "$old"
    exit 1
fi
echo "Migrated the VM workspace to $new"
