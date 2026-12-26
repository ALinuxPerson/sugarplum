# Darling forks

Which forks of Darling we have, and how to change them. What belongs in them at all is in [AGENTS.md](../AGENTS.md#darling-changes).

Our changes are commits in our forks, one per fix, on the branch `sugarplum`: our pinned upstream commit plus our fixes. Upstream's default branches stay untouched.

| Fork | Pinned by | Holds |
| --- | --- | --- |
| [`darling`](https://github.com/SugarplumProject/darling/tree/sugarplum) | `darling` here | The `mldr` fixes, and one commit that is ours only: `.gitmodules` with absolute addresses and our forks' pins |
| [`darlingserver`](https://github.com/SugarplumProject/darlingserver/tree/sugarplum), [`darling-iokitd`](https://github.com/SugarplumProject/darling-iokitd/tree/sugarplum) | The `darling` fork | One fix each |
| [`darling-dyld`](https://github.com/SugarplumProject/darling-dyld/tree/cache-probe) | `darling-dyld` here | The experimental dyld, on the branch `cache-probe`. The `darling` fork pins the stock dyld, which must stay stock. |

- **Not checked out**: `darling/` and `darling-dyld/` are empty (`update = none`), because Darling has 159 submodules and file names that collide on a Mac. The pins say what `just build-darling` and `just build-dyld-probe` fetch and build. Make a change in a clone of the fork elsewhere.
- **Changing a fork**: commit on its branch, push it, move the pin in the `darling` fork if it is a submodule there, then move the pin here (`git update-index --cacheinfo 160000,SHA,darling`). `just vm-test` says so if Darling was not built from the pin.
- **Rebasing** onto newer upstream: tag the old tip `sugarplum-YYYYMMDD` and push the tag first, so that every commit we ever pinned stays reachable. Drop the fixes that upstream has: it already has its own for `darlingserver` (pull request 298) and `iokitd` (35).

## Building

- `just build-darling` builds Darling from the pin into `dist/` (about 50 minutes on the development Mac), and `just vm-bootstrap` installs it on the VM. `just build-darling --sync-only` only fetches the sources.
- `just build-dyld-probe` builds the experimental dyld. It checks that its branch starts at the stock dyld commit that Darling pins, so rebase it when that commit moves.
