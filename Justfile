set positional-arguments

# List available workflows
default:
    @just --list

# Run every offline check: this repository's, and each submodule's in its own development shell
check: check-here
    scripts/in-submodule.sh rust just check
    scripts/in-submodule.sh compat just check
    scripts/in-submodule.sh skylight-protocol just check
    scripts/in-submodule.sh macos-internals just check

# The same without Clippy, the Cargo tests and rustdoc, which take minutes
check-quick: check-here
    scripts/in-submodule.sh rust just check-quick
    scripts/in-submodule.sh compat just check
    scripts/in-submodule.sh skylight-protocol just check
    scripts/in-submodule.sh macos-internals just check

# This repository's own checks: Markdown links and the harness tools' offline tests
check-here: check-links (_checked-out "rust" "skylight-protocol")
    python3 harness/tools/skylight-mig-table.py --self-test
    python3 harness/tools/skylight-mig-table.py --check skylight-protocol/20G1443.tsv
    python3 harness/tools/skylight-mig-table.py --check-rust rust/crates/skylight-protocol/base/src/table.rs
    python3 harness/macos-probe/mig-samples.py --self-test
    python3 harness/macos-probe/event-stream.py --self-test
    python3 harness/macos-probe/mig-fixture.py --self-test
    python3 harness/tools/symbolize-frames.py --self-test
    python3 harness/tests/sugarplum-vm-input-latency.py --self-test
    python3 harness/tests/sugarplum-vm-keyboard-layout.py --self-test
    bash harness/tests/test-relay-harness.sh
    bash harness/tests/test-sddm-session.sh
    bash harness/tests/test-readiness.sh
    bash harness/tests/test-icons.sh
    bash harness/tests/test-vm-forward.sh
    bash harness/tests/test-vm-current.sh
    bash scripts/test-agent-lock.sh
    bash scripts/test-darling-sources.sh

# Check the local links and heading anchors of every Markdown file that is tracked or could be (no web links)
check-links:
    #!/usr/bin/env bash
    set -euo pipefail
    files=()
    while IFS= read -r -d '' file; do
        # Git still lists a file that was deleted without `git rm`.
        if [[ -f $file ]]; then files+=("$file"); fi
    done < <(git ls-files -coz --exclude-standard -- '*.md')
    if ((${#files[@]} == 0)); then echo 'check-links: git listed no Markdown files' >&2; exit 1; fi
    lychee --offline --include-fragments --no-progress -- "${files[@]}"

# Stops with a hint if one of these submodules has no files
_checked-out +names:
    @for name in "$@"; do [ -e "$name/.git" ] || { echo "$name is not checked out; run git submodule update --init" >&2; exit 1; }; done

# Cross-compile the compositor for Debian x86_64 into dist/windowserver using OrbStack: [--rebuild-image | --check | --test]
build-windowserver *args: (_checked-out "rust")
    #!/usr/bin/env bash
    set -euo pipefail
    recordings=logs/vm/bigsur/scenarios-20261221
    # The recordings test of --test runs if the Big Sur recordings are here.
    if [[ -z ${SUGARPLUM_HARNESS_MIG_RECORDINGS:-} && -d $recordings ]]; then export SUGARPLUM_HARNESS_MIG_RECORDINGS=$recordings; fi
    bash rust/scripts/build-windowserver.sh "$@" dist/windowserver

# The Linux tests of the compositor and its crates, run in a linux/amd64 container
test-linux: (build-windowserver "--test")

# Cross-build Darling using OrbStack
build-darling *args:
    bash scripts/cross-build-darling.sh "$@"

# Build and check the overlay libraries, the readback library, the Mach relay and the test programs on macOS (the builds that need no Apple files)
build-overlays: (_checked-out "rust" "compat")
    bash compat/build-overlays.sh dist/overlays
    bash compat/shims/build-finder-compat.sh dist/overlays
    scripts/in-submodule.sh rust scripts/build-mach-o.sh "$PWD/dist/mach-o"
    bash harness/probes/build.sh dist/probes

# Extract Big Sur media with --media PKG or --ota-zip ZIP
extract-media +args:
    bash scripts/extract-media.sh "$@"

# Make the VM's files current and install them for the VM's sugarplum session
deploy:
    harness/vm/vm-deploy.sh

# Build and copy to the VM whatever is out of date (vm-test does this itself)
vm-stage:
    harness/vm/vm-stage.sh

# Start a development VM (vm="debian" or "bigsur") and wait for SSH; extra args: --timeout N, -- START_ARGS
vm-up vm="debian" *args:
    harness/vm/vm-up.sh --vm "$1" "${@:2}"

# Shut a development VM down (--timeout N, --force)
vm-down vm="debian" *args:
    harness/vm/vm-down.sh --vm "$1" "${@:2}"

# Capture a running VM's screen as PNG: `just vm-screenshot bigsur [OUT.png]`
vm-screenshot vm="debian" *args:
    harness/vm/vm-screenshot.sh --vm "$1" "${@:2}"

# List, create or restore qcow2 snapshots of a stopped VM: `just vm-snapshot bigsur list`, `just vm-snapshot bigsur create NAME [DESCRIPTION]`, `just vm-snapshot bigsur restore NAME`
vm-snapshot vm="debian" *args:
    harness/vm/vm-snapshot.sh --vm "$1" "${@:2}"

# Run a VM test (default: paired) on the current tree, building and staging what is out of date first
vm-test mode="paired":
    harness/vm/vm-test.sh "$1"

# Set up a clean Debian VM from the Big Sur installer and the Darling archive (--check only reports; see harness/README.md)
vm-bootstrap *args:
    harness/vm/vm-bootstrap.sh "$@"

# Build dist/dyld-cache-probe from the Darling volumes (does not rebuild Darling)
build-dyld-probe *args:
    bash scripts/build-dyld-probe.sh "$@"

# Use the Git hooks, here and in the submodules (once per clone, and again in a new worktree, whose submodules are clones of their own): no commit while another AI agent holds the tree, and in rust none with MIG message docs out of shape
install-git-hooks:
    git config core.hooksPath scripts/git-hooks
    git submodule foreach --quiet 'if [ -d scripts/git-hooks ]; then hooks=scripts/git-hooks; else hooks=../scripts/git-hooks; fi; git config core.hooksPath "$hooks"; echo "$sm_path: $hooks"'
