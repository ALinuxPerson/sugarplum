# Are We Desktop Yet?

# No.

**But** on our Linux development VM, you can log in to Finder and the Dock, launch Calculator and switch between apps.

_Last updated: December 15, 2026._

## What is this?

Sugarplum is an attempt to use the macOS desktop on a Linux computer. The apps are Apple's, unmodified, from macOS Big Sur 11.7.11 for Intel Macs. [Darling](https://www.darlinghq.org/) lets Linux run Mac programs, and Sugarplum adds the missing pieces needed to put their windows on screen and send them your mouse and keyboard.

"Desktop" means you could log in to it and get your everyday work done.

## Where we are

| Question | Answer |
| --- | --- |
| Can it run Mac apps? | **Yes**, a few, on our development VM. |
| Can it run a whole desktop session? | **A basic session on the VM.** Finder and the Dock start together at login. |
| Can you try it? | **No.** There is no installer. |
| Can you use it every day? | **No.** |

## What works today

All of this has been checked on one virtual machine running Debian 13.

- **Calculator** opens and does sums.
- **TextEdit** opens, accepts typing, resizes and closes.
- **Finder** opens a folder, shows what's in it, and lets you select and move around.
- **Dock** shows up, launches Calculator, and brings it back after you switch to Finder.
- **Menu bar** follows the app you're using, and menu commands work in Finder, TextEdit and Calculator.
- **High-resolution screens** can show the desktop at 2×. Windows and the menu bar keep their size while text looks sharper.
- **Eject and Time Machine** appear together in a test session. You can open and close either menu while Finder stays active. The VM shows “No Drives” and “Time Machine Not Configured”. Ejecting a disk and using Time Machine are untested.
- **Control Center** and **Wi-Fi** open below their icons alongside the clock, Eject and Time Machine in the test session. Click the same icon again to close the panel. Finder keeps its menus and the clock shows the VM’s local time. Changing Linux settings from these panels is untested.

## What doesn't work yet

- **Desktop polish.** Finder shows an iCloud warning at login.
- **Installing it.** Setting it up takes developer work.
- **Real computers.** The desktop hasn't been tested outside the virtual machine.
- **Display settings.** You can't yet choose a fractional scale such as 1.5× in the Displays pane.
- **Finder icons.** Finder shows placeholder icons for text files and lists iCloud Drive twice.
- **Most other apps and system features.** If it isn't listed under "What works today", assume it doesn't.

## When does the answer change?

| Stage | What it means for you |
| --- | --- |
| **Now: prototype** | Only the developers use it. |
| **Alpha** | You can install it and try it. Expect things to break. |
| **Beta** | The features for version 1.0 are all there, and we're fixing bugs. |
| **1.0** | You can use it as your desktop. The answer becomes **yes**. |

There are no dates. The [roadmap](../ROADMAP.md) lists what each stage requires.

## Will I need a Mac?

Sugarplum won't ship Apple's files. The plan is for you to [supply your own copy of macOS](roadmap-backlog.md#18-install-from-your-own-macos-media), and the installer will take what it needs from it.
