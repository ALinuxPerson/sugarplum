#!/usr/bin/env python3
"""Check local links and heading anchors in the repository's Markdown files.

Run from anywhere in the repository: python3 harness/check-md-links.py [FILE...]
Without arguments it checks every tracked or untracked, non-ignored .md file.
Prints each broken link and exits nonzero if there is one.
"""

import re
import subprocess
import sys
from pathlib import Path
from urllib.parse import unquote

root = Path(__file__).resolve().parent.parent


def anchors(path):
    """GitHub-style anchors for the headings outside code fences."""
    found, fenced = set(), False
    for line in path.read_text().splitlines():
        if line.lstrip().startswith("```"):
            fenced = not fenced
        elif not fenced and (heading := re.match(r"#{1,6}\s+(.*)", line)):
            text = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", heading[1]).strip().lower()
            slug = re.sub(r"[^\w\- ]", "", text).replace(" ", "-")
            count = sum(1 for a in found if re.fullmatch(re.escape(slug) + r"(-\d+)?", a))
            found.add(f"{slug}-{count}" if count else slug)
    return found


def markdown_files():
    git = "/Library/Developer/CommandLineTools/usr/bin/git"
    listed = subprocess.run(
        [git if Path(git).exists() else "git", "ls-files", "-co", "--exclude-standard", "*.md"],
        cwd=root, check=True, capture_output=True, text=True,
    ).stdout.split("\n")
    return [root / name for name in listed if name and (root / name).exists()]


files = [Path(a).resolve() for a in sys.argv[1:]] or markdown_files()
checked = broken = 0
for source in files:
    text = re.sub(r"```.*?```|`[^`\n]*`", "", source.read_text(), flags=re.S)
    for target in re.findall(r"\]\(([^)\s]+)\)", text):
        if re.match(r"[a-z]+:", target):
            continue
        checked += 1
        path, _, anchor = unquote(target).partition("#")
        # Links may carry a :line suffix.
        path = re.sub(r":\d+$", "", path)
        destination = (source.parent / path).resolve() if path else source
        if not destination.exists() or (
            anchor and destination.suffix == ".md" and anchor not in anchors(destination)
        ):
            broken += 1
            print(f"{source.relative_to(root)}: {target}")
print(f"checked {checked} local links in {len(files)} files, {broken} broken")
sys.exit(1 if broken else 0)
