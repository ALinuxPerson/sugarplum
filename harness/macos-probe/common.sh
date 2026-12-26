# Shared by launch.sh, scenario.sh and reset.sh (guest-side, sourced; not run). Provides:
#   as_root CMD...        sudo with SUGARPLUM_HARNESS_SUDO_PASSWORD when set (else sudo prompts)
#   gui_user, gui_uid     the logged-in user (the one running the script)
#   gui_user_run CMD...   run CMD as that user inside the GUI session (launchctl asuser), stdin from /dev/null
#   notification_center_restart   makes NotificationCenter reread its prefs and drops showing banners
as_root() {
    if [[ -n "${SUGARPLUM_HARNESS_SUDO_PASSWORD:-}" ]]; then
        printf '%s\n' "$SUGARPLUM_HARNESS_SUDO_PASSWORD" | sudo -S -p '' "$@"
    else
        sudo "$@"
    fi
}
gui_user=$(id -un)
gui_uid=$(id -u)
gui_user_run() { as_root launchctl asuser "$gui_uid" sudo -u "$gui_user" "$@" </dev/null; }
notification_center_restart() { gui_user_run /usr/bin/killall NotificationCenter 2>/dev/null || true; }
