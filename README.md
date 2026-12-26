# Sugarplum

Sugarplum aims to run Apple's macOS Big Sur desktop and apps on Linux, using [Darling](https://www.darlinghq.org/).

## Are We Desktop Yet?

# No.

**But** on our Linux development VM, you can log in to Finder and the Dock, launch Calculator and switch between apps.

[What works, what doesn't, and what "yes" means →](docs/ARE_WE_DESKTOP_YET.md)

## Screenshots

Captured on the development VM. Apple's apps and interface are shown as they currently run, rough edges included.

### Full desktop session

![Calculator showing 5 above a Finder folder and the Dock after login](docs/screenshots/desktop-session.png)

### Calculator and the Dock

![Calculator open above the Dock](docs/screenshots/calculator-dock.png)

### Finder

![Finder showing a folder with two text files and a subfolder](docs/screenshots/finder.png)

### TextEdit

![TextEdit with typed text and its menu bar](docs/screenshots/textedit.png)

### Menus

![Calculator's View menu open over the scientific keypad](docs/screenshots/menus.png)

### Eject and Time Machine in the SystemUIServer test session

![Eject menu showing No Drives while Finder retains the menu bar](docs/screenshots/eject-menu.png)

![Time Machine menu showing Time Machine Not Configured while Finder retains the menu bar](docs/screenshots/timemachine-menu.png)

### ControlCenter in its test session

![Control Center open below Finder’s menu bar alongside Wi-Fi, Clock, Time Machine and Eject](docs/screenshots/controlcenter-menubar.png)

## Nix

`nix develop` (or `direnv allow`) gives a shell with the Rust toolchain and the repo's tools (`just`, `7zz`, `xar`, `ipsw`, `shellcheck` and more). On macOS it keeps Apple's Command Line Tools for compiling, as the scripts expect, and Rosetta is still needed for the `x86_64-apple-darwin` tests. On Linux, `nix build .#sugarplum-windowserver` builds the compositor.

## Getting the source

```sh
git clone --recurse-submodules https://github.com/SugarplumProject/sugarplum.git
```

This repository has the plans, the test harness and the scripts that build Darling. The other parts are repositories of their own, in folders here:

| Repository | Holds |
| --- | --- |
| [`rust`](https://github.com/SugarplumProject/rust) | The compositor and the rest of our Rust code |
| [`compat`](https://github.com/SugarplumProject/compat) | The small libraries that get Big Sur's programs running on Darling |
| [`skylight-protocol`](https://github.com/SugarplumProject/skylight-protocol) | What Mac apps and WindowServer say to each other |
| [`macos-internals`](https://github.com/SugarplumProject/macos-internals) | Notes on how macOS works |
| [`darling`](https://github.com/SugarplumProject/darling/tree/sugarplum), [`darling-dyld`](https://github.com/SugarplumProject/darling-dyld/tree/cache-probe) | Our forks of Darling and its dyld. Their folders stay empty; the build fetches them. |

All issues are in [this repository](https://github.com/SugarplumProject/sugarplum/issues).

## License

Sugarplum is licensed under the [Mozilla Public License 2.0](LICENSE). Unless a file says otherwise, this notice applies to every file in the repository:

> This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0. If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.

Third-party material keeps its own license:

- Our [fork of Darling](https://github.com/SugarplumProject/darling/tree/sugarplum) and the forks of its parts stay under their own licenses. New files in them carry their own headers: GPL-3.0-or-later, and LGPL-2.1-or-later for Paul Kocher's Blowfish code (`mldr_blowfish.c`).
- The [fork of dyld](https://github.com/SugarplumProject/darling-dyld/tree/cache-probe) is Apple's code, under the Apple Public Source License 2.0.
- Apple's software and artwork in the [screenshots](docs/screenshots/) belong to Apple and are not covered.

---

_Sugarplum is an independent project, not affiliated with or endorsed by Apple Inc. It does not distribute Apple software, and Apple owns its trademarks and the artwork shown in the screenshots. You are responsible for complying with Apple's license terms. The software is provided as is, without warranty. See [Legal](docs/LEGAL.md)._
