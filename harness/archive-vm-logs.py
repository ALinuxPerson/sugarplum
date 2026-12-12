#!/usr/bin/env python3
"""Keep five Git-tracked Debian 13 VM evidence batches in the checkout."""

import argparse
import fcntl
import os
import re
import subprocess
import sys
import tarfile
import tempfile
from collections import defaultdict
from pathlib import Path
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parent.parent
VM_LOGS = Path("dist/logs/debian13-vm")
ARCHIVE = VM_LOGS.with_name("debian13-evidence.tar.zstd")
LIMIT = 5
LINK = re.compile(r"```.*?```|`[^`\n]*`|\[([^\[\]\n]+)\]\(([^)\s]+)\)", re.S)


def git(*args):
    return subprocess.check_output(["git", *args])


def paths(data):
    return [Path(os.fsdecode(name)) for name in data.split(b"\0") if name]


def tracked(*patterns):
    return paths(git("ls-files", "-z", "--", *patterns))


def batch_for(path):
    return VM_LOGS / path.parts[len(VM_LOGS.parts)]


def newest_first(batches):
    staged = {
        batch_for(path)
        for path in paths(git("diff", "--cached", "--name-only", "-z", "--", VM_LOGS))
    }

    def recency(batch):
        committed = git("log", "-1", "--format=%ct", "--", batch)
        capture = re.search(r"\d{8}(?:-\d{6})?", batch.name)
        return batch in staged, int(committed or 0), capture[0] if capture else "", batch.name

    return sorted(batches, key=recency, reverse=True)


def update_archive(files):
    with tempfile.TemporaryDirectory(dir=ARCHIVE.parent) as temp:
        raw = Path(temp) / "evidence.tar"
        compressed = raw.with_suffix(".tar.zstd")
        if ARCHIVE.exists():
            with raw.open("wb") as output:
                subprocess.run(["zstd", "-dc", ARCHIVE], stdout=output, check=True)

        with tarfile.open(raw, "a", format=tarfile.PAX_FORMAT) as archive:
            members = {member.name: member for member in archive.getmembers()}
            for path in files:
                name = path.as_posix()
                previous = members.get(name)
                if previous is not None:
                    if not previous.isfile() or archive.extractfile(previous).read() != path.read_bytes():
                        raise ValueError(f"Archive already contains different data for {path}")
                    continue

                info = archive.gettarinfo(name)
                if not info.isfile():
                    raise ValueError(f"Expected a regular evidence file at {path}")
                info.uid = info.gid = info.mtime = 0
                info.uname = info.gname = ""
                with path.open("rb") as data:
                    archive.addfile(info, data)

        subprocess.run(["zstd", "-q", "-19", raw, "-o", compressed], check=True)
        subprocess.run(["zstd", "-tq", compressed], check=True)
        compressed.replace(ARCHIVE)


def update_citations(files):
    destinations = {path.resolve() for path in files}
    destinations.update(
        parent.resolve() for path in files for parent in path.parents if VM_LOGS in parent.parents
    )
    for doc in tracked("*.md"):
        if doc.is_symlink() or not doc.is_file() or doc.resolve() in destinations:
            continue
        archive_link = os.path.relpath(ARCHIVE, doc.parent)

        def replace(match):
            label, link = match.groups()
            if link is None:
                return match[0]
            destination = (doc.parent / unquote(link)).resolve()
            if destination not in destinations:
                return match[0]
            return f"[{label}]({archive_link}) (`{destination.relative_to(ROOT)}`)"

        original = doc.read_text()
        updated = LINK.sub(replace, original)
        if updated != original:
            doc.write_text(updated)


def remove_archived(files):
    for path in files:
        path.unlink()
        for parent in path.parents:
            if parent == VM_LOGS or any(parent.iterdir()):
                break
            parent.rmdir()


def enforce(check):
    batches = defaultdict(list)
    for path in tracked(VM_LOGS):
        batches[batch_for(path)].append(path)

    count = len(batches)
    if count <= LIMIT:
        print(f"{count} tracked VM evidence batches (limit {LIMIT}).")
        return 0
    if check:
        print(f"{count} tracked VM evidence batches exceed the limit of {LIMIT}. "
              "Run 'just archive-vm-logs' and stage the resulting changes.", file=sys.stderr)
        return 1

    older = newest_first(batches)[LIMIT:]
    files = sorted(path for batch in older for path in batches[batch])
    if subprocess.run(["git", "diff", "--quiet", "--", *older]).returncode:
        raise ValueError("The batches to archive have unstaged changes. "
                         "Finish collecting evidence and stage the intended files before rotating.")

    update_archive(files)
    update_citations(files)
    remove_archived(files)
    print(f"Archived {len(files)} files from {len(older)} batches. "
          "Stage the archive, removed paths, and updated Markdown before committing.")
    return 0


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="check the Git index without changing files")
    args = parser.parse_args()
    os.chdir(ROOT)
    if args.check:
        return enforce(check=True)

    directory = os.open(ARCHIVE.parent, os.O_RDONLY)
    try:
        try:
            fcntl.flock(directory, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            raise ValueError("Another archive rotation is running in this worktree.") from None
        return enforce(check=False)
    finally:
        os.close(directory)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, subprocess.CalledProcessError, tarfile.TarError, ValueError) as error:
        sys.exit(str(error))
