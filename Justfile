set positional-arguments

# List available workflows
default:
    @just --list

# Cross-compile the compositor for Debian x86_64 using OrbStack
build-windowserver *args:
    bash scripts/build-windowserver.sh "$@"

# Cross-build Darling using OrbStack
build-darling *args:
    bash scripts/cross-build-darling.sh "$@"

# Build and check the Big Sur compatibility overlays on macOS
build-overlays:
    bash dist/experiments/big-sur-cache/build-compat-overlays.sh

# Extract Big Sur media with --media PKG or --ota-zip ZIP
extract-media +args:
    bash scripts/extract-media.sh "$@"

# Copy the test harness to the configured Debian VM
vm-stage:
    harness/vm-stage.sh

# Run the paired TextEdit and Calculator native Wayland test on the configured VM
vm-test mode="paired":
    harness/vm-test.sh "$1"

# Archive older Git-tracked VM evidence, or check the staged batch count
archive-vm-logs *args:
    python3 harness/archive-vm-logs.py "$@"
