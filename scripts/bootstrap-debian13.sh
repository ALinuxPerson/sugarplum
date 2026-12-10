#!/usr/bin/env bash
# bootstrap-debian13.sh - prepare a fresh Debian 13 (x86_64) machine for aqua4darling.
# Builds and installs Darling at a pinned commit, records the environment,
# and runs CLI and GUI (nested X11) smoke tests.
set -Eeuo pipefail

DEFAULT_COMMIT="24865bfc2675469af58f894c72dc68db4a6c2bd1"
DARLING_URL="https://github.com/darlinghq/darling.git"

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PATCHDIR="$SCRIPT_DIR/../patches/darling"
# shellcheck source=lib/darling-patches.sh
source "$SCRIPT_DIR/lib/darling-patches.sh"
WORKDIR="${HOME}/aqua4darling-work"
DARLING_COMMIT="$DEFAULT_COMMIT"
JOBS="$(nproc)"
SKIP_DEPS=0
SKIP_BUILD=0
SMOKE_ONLY=0
SMOKE_TIMEOUT=20
FORCE=0
FROM_TARBALL=""

TS="$(date +%Y%m%d-%H%M%S)"
LOGDIR=""
SRCDIR=""
BUILD_LOG=""
ENV_FILE=""
SUBMOD_FILE=""
CLI_LOG=""
TEXTEDIT_LOG=""
TEXTEDIT_XWD=""

XEPHYR_PID=""
APP_PID=""
SUDO_KEEPALIVE_PID=""
APP_STARTED_DARLING=0
CLI_RESULT="not run"
GUI_RESULT="not run"

DEPS=(
  cmake clang bison flex xz-utils libfuse-dev libudev-dev pkg-config
  libc6-dev-i386 libcap2-bin git git-lfs libglu1-mesa-dev libcairo2-dev
  libgl1-mesa-dev libtiff5-dev libfreetype6-dev libxml2-dev libegl1-mesa-dev
  libfontconfig1-dev libbsd-dev libxrandr-dev libxcursor-dev libgif-dev
  libpulse-dev libavformat-dev libavcodec-dev libswresample-dev libdbus-1-dev
  libxkbfile-dev libssl-dev llvm-dev libvulkan-dev libcurl4-openssl-dev
  libedit-dev
  xserver-xephyr x11-utils x11-apps mesa-utils vulkan-tools
  zstd
)

log()  { printf '[%s] %s\n' "$(date +%H:%M:%S)" "$*"; }
warn() { printf '[%s] WARNING: %s\n' "$(date +%H:%M:%S)" "$*" >&2; }
die()  { printf '[%s] ERROR: %s\n' "$(date +%H:%M:%S)" "$*" >&2; exit 1; }

# shellcheck disable=SC2329  # invoked via trap
on_err() {
  local rc="$1" line="$2" cmd="$3"
  printf 'ERROR: command failed (exit %s) at line %s: %s\n' "$rc" "$line" "$cmd" >&2
}
trap 'on_err "$?" "$LINENO" "$BASH_COMMAND"' ERR

# shellcheck disable=SC2329  # invoked via trap
cleanup() {
  local rc=$?
  trap - ERR
  set +e
  if [[ -n "$APP_PID" ]] && kill -0 "$APP_PID" 2>/dev/null; then
    kill -TERM -- "-$APP_PID" 2>/dev/null || kill -TERM "$APP_PID" 2>/dev/null
    sleep 1
    kill -KILL -- "-$APP_PID" 2>/dev/null || kill -KILL "$APP_PID" 2>/dev/null
  fi
  if [[ "$APP_STARTED_DARLING" -eq 1 ]] && command -v darling >/dev/null 2>&1; then
    timeout 30 darling shutdown >/dev/null 2>&1
  fi
  if [[ -n "$XEPHYR_PID" ]] && kill -0 "$XEPHYR_PID" 2>/dev/null; then
    kill -TERM "$XEPHYR_PID" 2>/dev/null
    sleep 1
    kill -KILL "$XEPHYR_PID" 2>/dev/null
  fi
  if [[ -n "$SUDO_KEEPALIVE_PID" ]]; then
    kill "$SUDO_KEEPALIVE_PID" 2>/dev/null
  fi
  exit "$rc"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

usage() {
  cat <<USAGE
Usage: ${0##*/} [options]

Prepare a fresh Debian 13 (trixie) x86_64 machine: install dependencies, build
and install Darling at a pinned commit, record the environment, run smoke tests.
Must not be run as root; sudo is used for privileged steps.

Options:
  --workdir DIR          Work directory holding darling/ and logs/
                         (default: \$HOME/aqua4darling-work)
  --darling-commit SHA   Darling commit to build (default: ${DEFAULT_COMMIT})
  --jobs N               Parallel make jobs (default: nproc = $(nproc))
  --skip-deps            Do not install apt dependencies
  --skip-build           Do not build/install Darling (sources are still synced)
  --from-tarball FILE    Install a prebuilt tarball (from scripts/cross-build-darling.sh)
                         instead of building. Implies --skip-build and no source sync;
                         dependencies are still installed. FILE.sha256 and the sibling
                         <FILE without .tar.zst>.manifest.txt are used if present.
  --smoke-only           Only write the environment record and run smoke tests
  --smoke-timeout SECS   Seconds to wait for the TextEdit window (default: 20)
  --force                Bypass the distro and architecture checks only
  -h, --help             Show this help

Logs go to <workdir>/logs/. Exit status reflects the GUI smoke test result.
USAGE
}

need_arg() { [[ $# -ge 2 && -n "${2:-}" ]] || die "option $1 needs a value"; }
is_uint()  { [[ "$1" =~ ^[0-9]+$ ]] && [[ "$1" -gt 0 ]]; }

parse_args() {
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --workdir)        need_arg "$@"; WORKDIR="$2"; shift 2 ;;
      --darling-commit) need_arg "$@"; DARLING_COMMIT="$2"; shift 2 ;;
      --jobs)           need_arg "$@"; JOBS="$2"; shift 2 ;;
      --skip-deps)      SKIP_DEPS=1; shift ;;
      --skip-build)     SKIP_BUILD=1; shift ;;
      --smoke-only)     SMOKE_ONLY=1; shift ;;
      --from-tarball)   need_arg "$@"; FROM_TARBALL="$2"; shift 2 ;;
      --smoke-timeout)  need_arg "$@"; SMOKE_TIMEOUT="$2"; shift 2 ;;
      --force)          FORCE=1; shift ;;
      -h|--help)        usage; exit 0 ;;
      *) usage >&2; die "unknown option: $1" ;;
    esac
  done
  is_uint "$JOBS" || die "--jobs must be a positive integer"
  is_uint "$SMOKE_TIMEOUT" || die "--smoke-timeout must be a positive integer"
  [[ "$DARLING_COMMIT" =~ ^[0-9a-fA-F]{7,40}$ ]] || die "--darling-commit must be a hex SHA"
  if [[ -n "$FROM_TARBALL" ]]; then
    [[ "$SMOKE_ONLY" -eq 0 ]] || die "--from-tarball and --smoke-only are mutually exclusive"
    [[ -f "$FROM_TARBALL" ]] || die "not a file: $FROM_TARBALL"
    FROM_TARBALL="$(cd "$(dirname "$FROM_TARBALL")" && pwd)/$(basename "$FROM_TARBALL")"
    SKIP_BUILD=1
  fi
  if [[ "$SMOKE_ONLY" -eq 1 ]]; then
    SKIP_DEPS=1
    SKIP_BUILD=1
  fi
}

# ---------------------------------------------------------------- preflight
preflight() {
  [[ "$(id -u)" -ne 0 ]] || die "do not run as root; the script calls sudo where needed"

  mkdir -p "$WORKDIR"
  WORKDIR="$(cd "$WORKDIR" && pwd)"
  LOGDIR="$WORKDIR/logs"
  SRCDIR="$WORKDIR/darling"
  mkdir -p "$LOGDIR"
  BUILD_LOG="$LOGDIR/build-$TS.log"
  ENV_FILE="$LOGDIR/env-$TS.txt"
  SUBMOD_FILE="$LOGDIR/submodules-$TS.txt"
  CLI_LOG="$LOGDIR/smoke-cli-$TS.log"
  TEXTEDIT_LOG="$LOGDIR/smoke-textedit-$TS.log"
  TEXTEDIT_XWD="$LOGDIR/smoke-textedit-$TS.xwd"

  local errors=0 id="" vid="" arch kernel kmaj mem_kb disk_kb

  # distro
  if [[ -r /etc/os-release ]]; then
    # shellcheck disable=SC1091  # exists only on the target machine
    id="$(. /etc/os-release && printf '%s' "${ID:-}")"
    # shellcheck disable=SC1091
    vid="$(. /etc/os-release && printf '%s' "${VERSION_ID:-}")"
  fi
  if [[ "$id" == "debian" && "$vid" == "13" ]]; then
    log "distro: Debian 13 OK"
  elif [[ "$FORCE" -eq 1 ]]; then
    warn "distro is '${id:-?} ${vid:-?}', not Debian 13 (continuing: --force)"
  else
    warn "distro is '${id:-?} ${vid:-?}', need Debian 13"; errors=$((errors+1))
  fi

  # arch
  arch="$(uname -m)"
  if [[ "$arch" == "x86_64" ]]; then
    log "arch: x86_64 OK"
  elif [[ "$FORCE" -eq 1 ]]; then
    warn "arch is '$arch', not x86_64 (continuing: --force)"
  else
    warn "arch is '$arch', need x86_64"; errors=$((errors+1))
  fi

  # kernel
  kernel="$(uname -r)"
  kmaj="${kernel%%.*}"
  if [[ "$kmaj" =~ ^[0-9]+$ && "$kmaj" -ge 5 ]]; then
    log "kernel: $kernel OK (>= 5.0)"
  else
    warn "kernel $kernel is older than 5.0"; errors=$((errors+1))
  fi

  # SSE3
  if grep -qwm1 pni /proc/cpuinfo; then
    log "cpu: SSE3 (pni) present OK"
  else
    warn "CPU lacks SSE3 (pni flag missing in /proc/cpuinfo)"; errors=$((errors+1))
  fi

  # RAM
  mem_kb="$(awk '/^MemTotal:/ {print $2}' /proc/meminfo)"
  if [[ "$mem_kb" -lt 3670016 ]]; then
    warn "RAM is $((mem_kb/1024)) MiB, need >= 4 GB"; errors=$((errors+1))
  elif [[ "$mem_kb" -lt 7864320 ]]; then
    warn "RAM is $((mem_kb/1024)) MiB; below 8 GB, the build may be slow or run out of memory"
  else
    log "RAM: $((mem_kb/1024)) MiB OK"
  fi

  # disk
  if [[ "$SKIP_BUILD" -eq 0 ]]; then
    disk_kb="$(df -Pk "$WORKDIR" | awk 'NR==2 {print $4}')"
    if [[ "$disk_kb" -lt $((25*1024*1024)) ]]; then
      warn "free disk in $WORKDIR is $((disk_kb/1024/1024)) GiB, need >= 25 GB"; errors=$((errors+1))
    else
      log "disk: $((disk_kb/1024/1024)) GiB free in $WORKDIR OK"
    fi
  fi

  echo
  echo "=== Preflight summary ==="
  echo "workdir:        $WORKDIR"
  echo "darling commit: $DARLING_COMMIT"
  echo "jobs:           $JOBS"
  echo "skip-deps=$SKIP_DEPS skip-build=$SKIP_BUILD smoke-only=$SMOKE_ONLY force=$FORCE"
  echo "smoke timeout:  ${SMOKE_TIMEOUT}s"
  echo "========================="
  echo
  [[ "$errors" -eq 0 ]] || die "preflight failed with $errors error(s)"
}

check_sudo() {
  if [[ "$SKIP_DEPS" -eq 1 && "$SKIP_BUILD" -eq 1 && -z "$FROM_TARBALL" ]]; then
    return 0
  fi
  log "checking sudo access"
  sudo -v || die "sudo is required for dependency install / Darling install"
  # Keep the sudo timestamp fresh: the build can outlast the default timeout.
  ( while true; do sleep 60; sudo -n -v 2>/dev/null || exit 0; done ) &
  SUDO_KEEPALIVE_PID=$!
}

# ---------------------------------------------------------------- deps
install_deps() {
  if [[ "$SKIP_DEPS" -eq 1 ]]; then
    log "skipping dependency install"
    return 0
  fi
  log "installing dependencies"
  sudo apt-get update
  sudo apt-get install -y "${DEPS[@]}"
}

# ---------------------------------------------------------------- sources
sync_sources() {
  if [[ "$SMOKE_ONLY" -eq 1 || -n "$FROM_TARBALL" ]]; then
    return 0
  fi
  # Newer git refuses some clone/submodule operations unless this is set.
  export GIT_CLONE_PROTECTION_ACTIVE=false

  if [[ ! -d "$SRCDIR/.git" ]]; then
    log "cloning Darling into $SRCDIR"
    git lfs install --skip-repo
    git clone --recursive "$DARLING_URL" "$SRCDIR"
  else
    log "fetching updates in $SRCDIR"
    git -C "$SRCDIR" fetch origin
  fi

  log "checking out $DARLING_COMMIT"
  git -C "$SRCDIR" checkout -f "$DARLING_COMMIT"
  darling_reset_tree "$SRCDIR"
  git -C "$SRCDIR" lfs install --local
  git -C "$SRCDIR" lfs pull
  darling_apply_patches "$SRCDIR" "$PATCHDIR"
}

# ---------------------------------------------------------------- build
prior_install_present() {
  command -v darling >/dev/null 2>&1 || [[ -e /usr/local/libexec/darling ]]
}

build_steps() {
  cd "$SRCDIR"
  if prior_install_present; then
    echo ">>> prior Darling install detected; running tools/uninstall"
    sudo tools/uninstall
  else
    echo ">>> no prior Darling install detected"
  fi
  mkdir -p build
  cd build
  echo ">>> cmake"
  cmake ..
  echo ">>> make -j$JOBS"
  make "-j$JOBS"
  echo ">>> make install"
  sudo make install
  git -C "$SRCDIR" rev-parse HEAD >"$WORKDIR/installed-commit"
}

build_darling() {
  if [[ "$SKIP_BUILD" -eq 1 ]]; then
    log "skipping build"
    return 0
  fi
  log "building Darling; log: $BUILD_LOG"
  build_steps 2>&1 | tee "$BUILD_LOG"
}

# ---------------------------------------------------------------- tarball
install_tarball() {
  [[ -n "$FROM_TARBALL" ]] || return 0
  local tb="$FROM_TARBALL" base manifest sum expected line path caps
  base="${tb%.tar.zst}"
  manifest="$base.manifest.txt"

  if [[ -f "$tb.sha256" ]]; then
    log "verifying $tb against $tb.sha256"
    expected="$(awk '{print $1; exit}' "$tb.sha256")"
    sum="$(sha256sum "$tb" | awk '{print $1}')"
    [[ "$sum" == "$expected" ]] || die "sha256 mismatch for $tb"
  else
    warn "no $tb.sha256 found; skipping checksum verification"
  fi
  [[ -f "$manifest" ]] || warn "no manifest at $manifest; capabilities cannot be re-applied"

  local bad
  bad="$(tar --zstd -tf "$tb" | grep -v '^usr/local/' || true)"
  if [[ -n "$bad" ]]; then
    echo "tarball has entries outside usr/local/; refusing:" >&2
    echo "$bad" | head -20 >&2
    die "unsafe tarball $tb"
  fi

  if prior_install_present; then
    log "removing prior install"
    command -v darling >/dev/null 2>&1 && { darling shutdown || true; }
    sudo rm -rf /usr/local/libexec/darling
  fi

  log "extracting $tb into /"
  sudo tar --numeric-owner --xattrs --no-overwrite-dir -xpf "$tb" --zstd -C /

  if [[ -f "$manifest" ]]; then
    while IFS= read -r line; do
      [[ "$line" == setcap:* ]] || continue
      line="${line#setcap: }"
      path="${line%% *}"
      caps="${line#* }"
      log "setcap $caps /usr/local/$path"
      sudo setcap "$caps" "/usr/local/$path"
    done <"$manifest"
    line="$(sed -n 's/^commit: *//p' "$manifest" | head -n1)"
    if [[ -n "$line" ]]; then
      printf '%s\n' "$line" >"$WORKDIR/installed-commit"
    else
      warn "no 'commit:' line in manifest; installed-commit not written"
    fi
  fi
}

# ---------------------------------------------------------------- env record
run_recorded() {
  # run_recorded TITLE CMD...: append "## TITLE" and output; tolerate failure.
  local title="$1"; shift
  {
    echo "## $title"
    "$@" 2>&1 || echo "(command failed with exit $?)"
    echo
  } >>"$ENV_FILE"
}

record_env() {
  log "writing environment record: $ENV_FILE"
  {
    echo "# aqua4darling environment record"
    echo "timestamp: $TS"
    echo "script args: workdir=$WORKDIR commit=$DARLING_COMMIT jobs=$JOBS skip-deps=$SKIP_DEPS skip-build=$SKIP_BUILD smoke-only=$SMOKE_ONLY"
    echo
  } >"$ENV_FILE"

  run_recorded "os-release" cat /etc/os-release
  run_recorded "uname -a" uname -a
  run_recorded "CPU model" bash -c "grep -m1 'model name' /proc/cpuinfo || echo unknown"
  run_recorded "RAM" bash -c "grep -E '^(MemTotal|SwapTotal):' /proc/meminfo"

  local inst="" head=""
  [[ -r "$WORKDIR/installed-commit" ]] && inst="$(head -n1 "$WORKDIR/installed-commit")"
  [[ -d "$SRCDIR/.git" ]] && head="$(git -C "$SRCDIR" rev-parse HEAD 2>/dev/null || true)"
  run_recorded "Installed Darling commit" echo "${inst:-unknown (no installed-commit marker)}"
  if [[ -n "$inst" && -n "$head" && "$inst" != "$head" ]]; then
    echo "WARNING: installed commit differs from source tree HEAD" >>"$ENV_FILE"
    warn "installed commit differs from source tree HEAD"
  fi

  if [[ -d "$SRCDIR/.git" ]]; then
    run_recorded "Darling source tree HEAD (git rev-parse HEAD)" git -C "$SRCDIR" rev-parse HEAD
    run_recorded "Darling submodules (git submodule status --recursive)" \
      git -C "$SRCDIR" submodule status --recursive
    git -C "$SRCDIR" submodule status --recursive >"$SUBMOD_FILE" 2>&1 \
      || echo "(git submodule status failed)" >>"$SUBMOD_FILE"
  else
    run_recorded "Darling commit" echo "no source tree at $SRCDIR"
    echo "no source tree at $SRCDIR" >"$SUBMOD_FILE"
  fi

  if [[ -n "$FROM_TARBALL" && -f "${FROM_TARBALL%.tar.zst}.manifest.txt" ]]; then
    run_recorded "Darling patches (from tarball manifest)" \
      grep '^patch:' "${FROM_TARBALL%.tar.zst}.manifest.txt"
  elif [[ "$SMOKE_ONLY" -eq 0 ]]; then
    run_recorded "Darling patches (repo series)" darling_patches_manifest "$PATCHDIR"
  fi

  run_recorded "clang --version" clang --version
  run_recorded "XDG_SESSION_TYPE" printenv XDG_SESSION_TYPE
  if [[ -n "${DISPLAY:-}" ]]; then
    run_recorded "glxinfo -B (DISPLAY=$DISPLAY)" glxinfo -B
  else
    run_recorded "glxinfo -B" echo "skipped: no DISPLAY available"
  fi
  run_recorded "vulkaninfo --summary" vulkaninfo --summary
}

# ---------------------------------------------------------------- smoke: CLI
smoke_cli() {
  log "smoke test 1: CLI (log: $CLI_LOG)"
  : >"$CLI_LOG"
  if ! command -v darling >/dev/null 2>&1; then
    echo "darling not found in PATH" | tee -a "$CLI_LOG"
    CLI_RESULT="FAIL (darling not installed)"
    return 0
  fi
  {
    echo "\$ darling shell uname -a"
    # Keep Darling from trying to configure the terminal in timeout's process group.
    timeout 180 darling shell uname -a || echo "(uname failed with exit $?)"
    echo "\$ darling shell sw_vers"
    timeout 60 darling shell sw_vers || echo "(sw_vers failed with exit $?; tolerated)"
  } </dev/null 2>&1 | tee -a "$CLI_LOG" || true
  # Judge by log content: the commands ran inside a pipeline subshell.
  if grep -q 'Darwin' "$CLI_LOG"; then
    CLI_RESULT="PASS"
  else
    CLI_RESULT="FAIL (no Darwin uname output)"
  fi
}

# ---------------------------------------------------------------- smoke: GUI
pick_display() {
  local n
  for n in $(seq 2 99); do
    if [[ ! -e "/tmp/.X11-unix/X$n" && ! -e "/tmp/.X$n-lock" ]]; then
      echo "$n"
      return 0
    fi
  done
  return 1
}

dexec() { timeout 60 darling shell /bin/zsh -c "$1" </dev/null 2>/dev/null | tr -d '\r'; }

locate_textedit() {
  local c found
  for c in /Applications/TextEdit.app /System/Applications/TextEdit.app; do
    if dexec "test -x '$c/Contents/MacOS/TextEdit' && echo yes" | grep -q yes; then
      echo "$c"
      return 0
    fi
  done
  found="$(dexec "find /Applications /System/Applications -name TextEdit.app -maxdepth 4 2>/dev/null" | head -n1 || true)"
  if [[ -n "$found" ]]; then
    echo "$found"
    return 0
  fi
  return 1
}

# Print ids of mapped (IsViewable) non-trivial top-level windows under root.
mapped_toplevels() {
  local d="$1" id info
  xwininfo -root -children -display "$d" 2>/dev/null \
    | grep -oE '^ +0x[0-9a-fA-F]+' | tr -d ' ' \
    | while read -r id; do
        info="$(xwininfo -id "$id" -display "$d" 2>/dev/null || true)"
        if grep -q 'Map State: IsViewable' <<<"$info" \
           && ! grep -qE 'Width: 1$' <<<"$info"; then
          echo "$id"
        fi
      done
}

smoke_gui() {
  log "smoke test 2: GUI via Xephyr (log: $TEXTEDIT_LOG)"
  : >"$TEXTEDIT_LOG"
  local n d app bin t0 wins="" ok=0 count

  if ! command -v Xephyr >/dev/null 2>&1; then
    echo "Xephyr not installed" | tee -a "$TEXTEDIT_LOG"; return 1
  fi
  if ! command -v darling >/dev/null 2>&1; then
    echo "darling not installed" | tee -a "$TEXTEDIT_LOG"; return 1
  fi

  n="$(pick_display)" || { echo "no free X display number" | tee -a "$TEXTEDIT_LOG"; return 1; }
  d=":$n"
  log "starting Xephyr on $d"
  Xephyr "$d" -screen 1280x800 -ac >"$LOGDIR/xephyr-$TS.log" 2>&1 &
  XEPHYR_PID=$!

  t0=$SECONDS
  until xdpyinfo -display "$d" >/dev/null 2>&1; do
    if ! kill -0 "$XEPHYR_PID" 2>/dev/null; then
      echo "Xephyr exited early (see $LOGDIR/xephyr-$TS.log)" | tee -a "$TEXTEDIT_LOG"
      return 1
    fi
    if (( SECONDS - t0 >= 10 )); then
      echo "timed out waiting for Xephyr on $d" | tee -a "$TEXTEDIT_LOG"
      return 1
    fi
    sleep 0.5
  done

  APP_STARTED_DARLING=1
  log "locating TextEdit inside the Darling prefix"
  if ! app="$(locate_textedit)"; then
    echo "could not locate TextEdit.app inside the prefix" | tee -a "$TEXTEDIT_LOG"
    return 1
  fi
  bin="$app/Contents/MacOS/TextEdit"
  log "TextEdit binary: $bin"

  export DISPLAY="$d"
  unset WAYLAND_DISPLAY
  # setsid gives the launcher its own process group so cleanup can kill it all.
  setsid darling shell /usr/bin/env STUB_VERBOSE=1 "$bin" </dev/null >>"$TEXTEDIT_LOG" 2>&1 &
  APP_PID=$!

  t0=$SECONDS
  while (( SECONDS - t0 < SMOKE_TIMEOUT )); do
    wins="$(mapped_toplevels "$d" || true)"
    if [[ -n "$wins" ]]; then ok=1; break; fi
    sleep 1
  done

  if [[ "$ok" -eq 1 ]]; then
    log "mapped window(s) found: $(echo "$wins" | tr '\n' ' ')"
    if xwd -root -display "$d" -out "$TEXTEDIT_XWD"; then
      log "screenshot saved: $TEXTEDIT_XWD"
    else
      warn "xwd screenshot failed"
    fi
    # Give the app a moment to emit more stub output before counting.
    sleep 2
  else
    warn "no mapped top-level window within ${SMOKE_TIMEOUT}s"
    xwininfo -root -tree -display "$d" >>"$TEXTEDIT_LOG" 2>&1 || true
  fi

  count="$(grep -c 'STUB:' "$TEXTEDIT_LOG" || true)"
  echo "STUB: lines in log: ${count:-0}"
  echo "Top 20 stubs:"
  grep -o 'STUB: [^ ]*' "$TEXTEDIT_LOG" | sort | uniq -c | sort -rn | head -20 || true

  [[ "$ok" -eq 1 ]]
}

# ---------------------------------------------------------------- summary
summary() {
  echo
  echo "=== Summary ==="
  echo "CLI smoke test: $CLI_RESULT"
  echo "GUI smoke test: $GUI_RESULT"
  echo "Logs:"
  local f
  for f in "$BUILD_LOG" "$ENV_FILE" "$SUBMOD_FILE" "$CLI_LOG" "$TEXTEDIT_LOG" \
           "$TEXTEDIT_XWD" "$LOGDIR/xephyr-$TS.log"; do
    [[ -e "$f" ]] && echo "  $f"
  done
  echo
  echo "Next step: copy the Big Sur InstallAssistant.pkg to this machine and run scripts/extract-media.sh"
}

main() {
  parse_args "$@"
  preflight
  check_sudo
  install_deps
  sync_sources
  build_darling
  install_tarball
  record_env

  smoke_cli

  local rc=0
  if [[ "$CLI_RESULT" != PASS* ]]; then
    GUI_RESULT="skipped (CLI smoke test failed)"
    rc=1
  else
    smoke_gui || rc=$?
    if [[ "$rc" -eq 0 ]]; then
      GUI_RESULT="PASS"
    else
      GUI_RESULT="FAIL"
    fi
  fi
  # Stop the GUI processes now so the summary is the last thing printed.
  summary
  echo "RESULT: GUI smoke test $GUI_RESULT"
  exit "$rc"
}

main "$@"
