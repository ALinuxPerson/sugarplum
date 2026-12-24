#!/usr/bin/env bash
# `just vm-stage`: makes the Debian VM's files current without running a test: builds what is out of date with the working
# tree and copies what differs to ~/sugarplum-work (vm-current.sh, which has the lists of builds and files). `just vm-test`
# does the same before every run. Fails when a build, a copy or a file is missing.
set -Eeuo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-env.sh
. "$here/vm-env.sh"
vm_select_env
vm_require debian
# shellcheck source=vm-current.sh
. "$here/vm-current.sh"
vm_make_current
