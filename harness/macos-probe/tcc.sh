#!/bin/bash
# Runs in the Big Sur guest (needs sudo; SIP is off on the VM so the system TCC.db is writable).
# Grants org.sugarplum.probe the Accessibility, ScreenCapture, ListenEvent and PostEvent services,
# with a code requirement blob for the identifier so the ad-hoc signature is accepted after every
# rebuild, then restarts tccd. Idempotent: prints each row it inserted or replaced.
#   tcc.sh [bundle-id]      (default org.sugarplum.probe; the password comes from
#                            SUGARPLUM_HARNESS_SUDO_PASSWORD, else sudo prompts)
set -Eeuo pipefail

client=${1:-org.sugarplum.probe}
db="/Library/Application Support/com.apple.TCC/TCC.db"
services=(kTCCServiceAccessibility kTCCServiceScreenCapture kTCCServiceListenEvent kTCCServicePostEvent)

as_root() {
    if [[ -n "${SUGARPLUM_HARNESS_SUDO_PASSWORD:-}" ]]; then
        printf '%s\n' "$SUGARPLUM_HARNESS_SUDO_PASSWORD" | sudo -S -p '' "$@"
    else
        sudo "$@"
    fi
}

tmp=$(mktemp -d /tmp/sugarplum-tcc.XXXXXX)
trap 'rm -rf "$tmp"' EXIT
# `identifier "X"` holds for any binary signed with that identifier (ad-hoc included).
csreq -r="identifier \"$client\"" -b "$tmp/csreq.bin"
csreq_hex=$(xxd -p "$tmp/csreq.bin" | tr -d '\n')

# TCC.db schema on 11.x: service, client, client_type, auth_value, auth_reason, auth_version,
# csreq, policy_id, indirect_object_identifier_type, indirect_object_identifier,
# indirect_object_code_identity, flags, last_modified.
sql="BEGIN;"
for svc in "${services[@]}"; do
    sql+="INSERT OR REPLACE INTO access (service, client, client_type, auth_value, auth_reason, auth_version, csreq, policy_id, indirect_object_identifier_type, indirect_object_identifier, indirect_object_code_identity, flags, last_modified) VALUES ('$svc', '$client', 0, 2, 4, 1, X'$csreq_hex', NULL, NULL, 'UNUSED', NULL, 0, strftime('%s','now'));"
done
sql+="COMMIT;"

echo "before:"
as_root sqlite3 "$db" "SELECT service, client, auth_value FROM access WHERE client='$client' ORDER BY service;" || true
as_root sqlite3 "$db" "$sql"
echo "after (auth_value 2 = allowed):"
as_root sqlite3 "$db" "SELECT service, client, auth_value, length(csreq) FROM access WHERE client='$client' ORDER BY service;"

as_root killall tccd 2>/dev/null || true
echo "tccd restarted"
