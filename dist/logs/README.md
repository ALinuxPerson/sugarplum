# Debian 13 evidence

[Recent VM evidence](debian13-vm/) contains the five newest committed evidence
batches from the December 12, 2026 archive cut. Each batch keeps its logs,
screenshots, and any nested runs together. The
[historical archive](debian13-evidence.tar.zstd) contains the earlier VM evidence
and the Debian 13 laptop bring-up evidence. Archived citations give the original
repository-relative path after the archive link.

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
