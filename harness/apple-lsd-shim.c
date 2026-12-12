// Experiment shim inserted into Apple's launchservicesd by aqua-vm-apple-lsd.sh.
// darlingserver stamps every audit token with audit session 0, while
// getaudit_addr in the same prefix reports session 100000. The daemon takes a
// session id from each place and aborts when they disagree.
#include <bsm/libbsm.h>

static au_asid_t a4d_audit_token_to_asid(audit_token_t token) {
    au_asid_t asid = audit_token_to_asid(token);
    return asid == 0 ? 100000 : asid;
}

__attribute__((used, section("__DATA,__interpose")))
static const struct { const void *replacement, *original; } interpose[] = {
    {(const void *)a4d_audit_token_to_asid, (const void *)audit_token_to_asid},
};
