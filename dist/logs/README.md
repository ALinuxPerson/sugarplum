# Debian 13 evidence

[Recent VM evidence](debian13-vm/) holds up to five Git-tracked batches. Each batch
keeps its logs, screenshots, and any nested runs in one top-level directory.
A loose tracked file at that level also counts as a batch. The
[historical archive](debian13-evidence.tar.zstd) contains the earlier VM evidence
and the Debian 13 laptop bring-up evidence. Archived citations give the original
repository-relative path after the archive link.

## Rotate completed evidence

Stage each new batch after collecting its files. Run `just archive-vm-logs` with
`zstd` installed. It reads the Git index, puts staged batches first, and orders
committed batches by their latest Git change. Batch names break timestamp ties.
It updates the archive and the affected links in tracked Markdown. Stage the
resulting archive, removals, and citation updates, then run
`just archive-vm-logs --check`. The same check runs on GitHub pushes and pull
requests. Untracked evidence stays local.

## Retrieve archived evidence

Run these commands from the repository root with `zstd` and `tar` installed.
List the archive members.

```sh
zstd -dc dist/logs/debian13-evidence.tar.zstd | tar -tf -
```

To print one log, use the member path from its citation.

```sh
zstd -dc dist/logs/debian13-evidence.tar.zstd |
  tar -xOf - dist/logs/debian13-vm/native-events-layout-de-harness-20261211.log
```

Extract the full archive into a temporary directory to browse it locally.

```sh
evidence_dir=$(mktemp -d)
zstd -dc dist/logs/debian13-evidence.tar.zstd | tar -xf - -C "$evidence_dir"
printf '%s\n' "$evidence_dir"
```
