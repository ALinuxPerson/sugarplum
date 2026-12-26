# What Apple's binaries expect from the system

Gaps in Darling that stopped a Big Sur `20G1443` binary. Each also records something macOS code relies on. All **[run]**, as of the pinned Darling commit; check again after a pin bump.

## Kernel

| Missing or different | Met by |
| --- | --- |
| `MPO_TG_BLOCK_TRACKING` in `mach_port_construct` | WindowServer |
| Mach trap 95 (`mk_timer_arm_leeway`) | WindowServer. `mk_timer_arm` can stand in |
| Mach trap 11, syscalls 499 and 530 | WindowServer and its client |
| Syscall 551 (`freadlink`) | PackageKit, through Finder |
| Audit session ID is always 0 in tokens | `launchservicesd` |
| Protected segment decryption | Finder, Dock, SystemUIServer |

- **Memory entries are shared between processes, but not with a file.** A `mach_make_memory_entry_64` entry sent to a second process in a message gives both the same pages, for a new entry (`MAP_MEM_NAMED_CREATE`) and for one made over an allocated region (`MAP_MEM_VM_SHARE`, where the first process keeps its original addresses): the first process read back what the second wrote. **[run]** An entry made over a file-backed `MAP_SHARED` mapping is different: the second process reported the bytes present when the entry was made, but what it wrote did not reach the file (checked from Linux), and by its own report it did not see a later write to the file from Linux. **[run]** A read-only entry refused a writable mapping with `KERN_INVALID_RIGHT`, by the second process's report. **[run]** On the Mac host (macOS, under Rosetta) the same probe passed all five cases, the file ones included; that run's output was not kept and it was not repeated on the Big Sur VM. **[inferred]** The pinned darlingserver's source backs every entry with its own memfd, so the entry is a copy of the file's pages, not the file. Checked with `just vm-test memory-entry` ([`memory_entry_probe.c`](../../overlays/src/memory_entry_probe.c)) on December 21, 2026, and again the same evening with the probe checking the id of every reply it reads: the same three cases passed and the same two failed.

## libxpc

| Stub | Effect |
| --- | --- |
| `xpc_dictionary_send_reply` does nothing | Async daemon replies are lost |
| `xpc_shmem_*` | No LaunchServices shared page |
| `xpc_copy_entitlement_for_token` | Entitlement checks see nothing |

## Services and libraries

- `libquarantine`: `NSBundle` cannot load plug-ins, and clearing state omits `ENOATTR`.
- Sandbox: `sandbox_check` can return `ENOSYS`, and Apple's profiles do not apply.
- `libdirhelper` and `confstr`: no user cache directory for some processes.
- `iokitd`: `IOSurfaceRoot` rejects the limits method (`0xd`) that Big Sur's framework calls.
- No `sharedfilelistd` or `tccd`, and no `runningboardd` that serves Apple's clients.
- File replacement through Foundation can fail with `ENOSYS`.
- `launchd` ignores a job plist that is group-writable.
- `libsystem_containermanager` and rootless calls are missing: `container_*`, `rootless_mkdir_datavault`, `rootless_convert_to_datavault`, `sandbox_container_path_for_audit_token`, `__user_local_dirname`. Trial, AppSandbox, AppContainer and ConfigurationProfiles import them.
- Darling's MonitorPanel, ClassroomKit, AccessibilitySupport, CoreML, EventKit, ConfigurationProfiles, KerberosHelper and `libScreenReader` lack classes, data or functions that Big Sur's ControlCenter stack binds. Use Apple's copies from the cache.
- Darling's stock SkyLight stubs return without writing out-parameters. A caller that reads a count from one, as MonitorPanel does from `SLSGetNumberOfDisplayModes`, gets stack garbage.

## Debug-level os_log

- Darling's `libsystem_trace` (`os_log.c`) answers `os_log_type_enabled()` true for every level and sends every `_os_log_impl` message, debug included, to syslogd over ASL (`_os_log_debug_impl` only forwards to it). Syslogd's rules store each one in `/var/log/libtrace_messages.asl` and `.log` and the ASL store. **[binary]** On macOS debug-level os_log is off by default: `os_log_type_enabled(log, OS_LOG_TYPE_DEBUG)` is false and callers skip formatting the message. **[binary]**
- During menu tracking `launchservicesd` alone logged about 600 messages a second, 82% of them debug (libxpc connection and LaunchServices cas), and darlingserver sat at about 25% CPU and syslogd's threads at about 33%, in the path of every synchronous LaunchServices request Finder makes. Measured with `perf`, `top -H` and the prefix's `var/log/libtrace_messages.log` on the Debian VM on December 20, 2026. **[run]**
- [`crash_trace.c`](../../overlays/src/crash_trace.c) now interposes `os_log_type_enabled`, `os_log_is_debug_enabled`, `_os_log_impl` and `_os_log_debug_impl`: debug is false or dropped before libsystem_trace, unless the environment has `OS_ACTIVITY_MODE=debug` (read once). Info, default, error and fault pass through, with the re-entrancy guard. With it, `menu-perf`'s 30 rapid clicks ended 1.9 to 2.1 s after the last one, against 2.4 to 2.7 s before, and launchservicesd's messages in the prefix log fell to Info only; `menus` and `paired` still pass. **[run]**
- The other `libsystem_trace` exports that take a log or type are stubs in this build: `os_log_pack_send_and_compose` and `os_log_pack_compose` return NULL, `_os_signpost_pack_send` and signposts do nothing, `os_log_pack_send` and `_os_log_internal` abort as unimplemented, so nothing else reaches syslogd. `os_log_is_enabled` answers true for any level and is left alone. **[binary]**
- To turn debug-level os_log back on for a VM run, set `SUGARPLUM_HARNESS_OS_LOG_DEBUG=1` (for example `SUGARPLUM_HARNESS_OS_LOG_DEBUG=1 just vm-test menu-perf`): the runners put `OS_ACTIVITY_MODE=debug` in the environment of the apps and of Apple's `launchservicesd`, `iconservicesd` and `iconservicesagent`. Runs whose check reads debug messages set it without the variable, for those processes only: Dock in `db`, `icons` and `dock-launch`, and the two icon services in `icons`.
