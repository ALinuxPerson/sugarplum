#!/usr/bin/env python3
"""Check the workspace's Cargo manifests against docs/RUST_STYLE.md ("Cargo Manifests").

Run from anywhere in the repository: python3 scripts/check-cargo-manifests.py [--self-test]
Checks the root Cargo.toml and every crate one or two levels below crates/: the root's list of members, inherited package
fields and lints, crate names, where dependencies are declared, and their order. Prints each violation as FILE:LINE and
exits nonzero if there is one. It only reports; it does not rewrite the manifests.
"""

import re
import sys
import tempfile
import tomllib
from pathlib import Path

PREFIX = "sugarplum-"
INHERITED = {"workspace": True}
PACKAGE_FIELDS = ("version", "edition", "license")
DEPENDENCY_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")
STRING_OR_COMMENT = re.compile(r'"(?:\\.|[^"\\])*"|\'[^\']*\'|#.*')
GLOB = re.compile(r"[*?[]")
KEY = re.compile(r"""\s*["']?([\w-]+)["']?\s*([.=])""")


def header_path(line):
    """The keys of a `[table]` or `[[table]]` header line."""
    node, path = tomllib.loads(line), []
    while node:
        if isinstance(node, list):
            node = node[0]
            continue
        key, node = next(iter(node.items()))
        path.append(key)
    return tuple(path)


def scan(text):
    """Table path -> (header line, [(name, line, blank lines before it, is dotted)]), in file order.

    tomllib drops lines and spacing, so this covers what it can't tell us.
    """
    tables, entries = {}, None
    depth = blanks = 0
    for number, line in enumerate(text.splitlines(), 1):
        code = STRING_OR_COMMENT.sub(lambda m: "" if m[0][0] == "#" else '""', line)
        if depth == 0:
            if not line.strip():
                blanks += 1
                continue
            if code.lstrip().startswith("["):
                entries = []
                tables[header_path(line)] = (number, entries)
                blanks = 0
                continue
            if entries is not None and (key := KEY.match(line)):
                if not entries or entries[-1][0] != key[1]:
                    entries.append((key[1], number, blanks, key[2] == "."))
                blanks = 0
        depth += sum(map(code.count, "[{")) - sum(map(code.count, "]}"))
    return tables


def dependency_tables(manifest):
    """(table path, entries) for each dependency table of a member, including target-specific ones."""
    scopes = [((), manifest)]
    scopes += [(("target", cfg), scope) for cfg, scope in manifest.get("target", {}).items()]
    for path, scope in scopes:
        for table in DEPENDENCY_TABLES:
            if table in scope:
                yield (*path, table), scope[table]


def is_workspace_crate(name):
    return name.startswith(PREFIX)


def check_order(entries):
    """Workspace crates, one blank line, then external crates, each group sorted with no blank lines in it."""
    previous = None
    for name, line, blanks, _ in entries:
        if previous is not None:
            before, after = is_workspace_crate(previous), is_workspace_crate(name)
            if after and not before:
                yield line, f"`{name}` must come before the external crates"
            elif before and not after:
                if blanks != 1:
                    yield line, f"put exactly one blank line between the {PREFIX}* and external crates"
            else:
                if name < previous:
                    yield line, f"`{name}` must be sorted before `{previous}`"
                if blanks:
                    yield line, f"remove the blank line before `{name}`"
        previous = name


def check_table(tables, path, dependencies):
    """The order of one dependency table, and that every entry is written directly in it."""
    line, entries = tables.get(path, (1, []))
    scanned = {name for name, *_ in entries}
    for name in dependencies:
        if name not in scanned:
            found = tables.get((*path, name), (line, []))[0]
            yield found, f"declare `{name}` as an entry of its dependency table, not in a table of its own"
    yield from check_order(entries)


def check_member(directory, text):
    manifest, tables = tomllib.loads(text), scan(text)

    def line_of(path, key=None):
        header, entries = tables.get(path, (1, []))
        return next((line for name, line, *_ in entries if name == key), header)

    package = manifest.get("package", {})
    name = package.get("name", "")
    if not is_workspace_crate(name):
        yield line_of(("package",), "name"), f"the crate name must start with `{PREFIX}`"
    if directory == "core":
        yield 1, "never name a crate directory `core`; use `base`"
    for field in PACKAGE_FIELDS:
        if package.get(field) != INHERITED:
            yield line_of(("package",), field), f"use `{field}.workspace = true`"
    if manifest.get("lints") != INHERITED:
        yield line_of(("lints",)), "inherit the lints with `[lints]` and `workspace = true`"

    for path, dependencies in dependency_tables(manifest):
        yield from check_table(tables, path, dependencies)
        dotted = {name: is_dotted for name, _, _, is_dotted in tables.get(path, (1, []))[1]}
        for name, spec in dependencies.items():
            line = line_of(path, name)
            if not isinstance(spec, dict) or spec.get("workspace") is not True:
                yield line, f"inherit `{name}` with `workspace = true` and declare it in the root manifest"
                continue
            allowed = {"workspace", "optional"} | ({"features"} if is_workspace_crate(name) else set())
            if extra := sorted(spec.keys() - allowed):
                yield line, f"move `{name}`'s {', '.join(f'`{key}`' for key in extra)} to the root manifest"
            if spec == INHERITED and not dotted.get(name, True):
                yield line, f"write `{name}.workspace = true`"


def check_root(text, members):
    """`members` maps each crate's name to its directory, relative to the root."""
    manifest, tables = tomllib.loads(text), scan(text)
    path = ("workspace", "dependencies")
    workspace = manifest.get("workspace", {})
    dependencies = workspace.get("dependencies", {})
    header, entries = tables.get(path, (1, []))
    lines = {name: line for name, line, *_ in entries}
    yield from check_table(tables, path, dependencies)
    listed = workspace.get("members", [])
    line = next((line for name, line, *_ in tables.get(("workspace",), (1, []))[1] if name == "members"), 1)
    for member in listed:
        if GLOB.search(member):
            yield line, f"name every crate in `members` instead of the glob `{member}`"
    for previous, member in zip(listed, listed[1:]):
        if member < previous:
            yield line, f"`{member}` must be sorted before `{previous}` in `members`"
    for directory in members.values():
        if directory not in listed:
            yield line, f"add `{directory}` to `members`"
    for name, directory in members.items():
        spec = dependencies.get(name)
        if spec is None:
            yield header, f"declare the workspace crate `{name}`"
        elif not isinstance(spec, dict) or spec.get("path") != directory:
            yield lines.get(name, header), f"`{name}` must have `path = \"{directory}\"`"
    for name in dependencies:
        if is_workspace_crate(name) and name not in members:
            yield lines.get(name, header), f"`{name}` is not a crate in crates/"


def check(root):
    """Every violation in the workspace at `root`, as `FILE:LINE: message`, and the number of manifests."""
    found, members = [], {}
    manifests = sorted([*root.glob("crates/*/Cargo.toml"), *root.glob("crates/*/*/Cargo.toml")])
    for path in manifests:
        text, directory = path.read_text(), path.parent.relative_to(root).as_posix()
        members[tomllib.loads(text).get("package", {}).get("name", directory)] = directory
        found += [(path, *violation) for violation in check_member(path.parent.name, text)]
    path = root / "Cargo.toml"
    found += [(path, *violation) for violation in check_root(path.read_text(), members)]
    return [f"{p.relative_to(root)}:{line}: {message}" for p, line, message in sorted(found)], len(manifests) + 1


SAMPLE_ROOT = """[workspace]
members = ["crates/a", "crates/a-base", "crates/group/d"]

[workspace.dependencies]
sugarplum-a = { path = "crates/a" }
sugarplum-a-base = { path = "crates/a-base", default-features = false }
sugarplum-group-d = { path = "crates/group/d" }

libc = "0.2"
objc2 = { version = "0.6", features = [
    "std", # a ] in a comment
] }
objc2-foundation = "0.3"
"""
SAMPLE_MEMBER = """[package]
name = "sugarplum-a"
version.workspace = true
edition.workspace = true
license.workspace = true

[lints]
workspace = true

[features]
z = [
    "dep:objc2",
]
a = []

[dependencies]
sugarplum-a-base = { workspace = true, features = ["x"] }

# Why libc is here.
libc.workspace = true
objc2 = { workspace = true, optional = true }

[target.'cfg(target_os = "macos")'.dev-dependencies]
objc2-foundation.workspace = true
"""


def self_test():
    def run(root=("", ""), member=("", "")):
        for text, (old, _) in ((SAMPLE_ROOT, root), (SAMPLE_MEMBER, member)):
            assert old in text, old
        with tempfile.TemporaryDirectory() as directory:
            base = Path(directory)
            files = {
                "Cargo.toml": SAMPLE_ROOT.replace(*root, 1),
                "crates/a/Cargo.toml": SAMPLE_MEMBER.replace(*member, 1),
                "crates/a-base/Cargo.toml": SAMPLE_MEMBER.split("[features]")[0].replace("-a\"", "-a-base\""),
                "crates/group/d/Cargo.toml": SAMPLE_MEMBER.split("[features]")[0].replace("-a\"", "-group-d\""),
            }
            for name, text in files.items():
                (base / name).parent.mkdir(parents=True, exist_ok=True)
                (base / name).write_text(text)
            return check(base)[0]

    assert run() == [], run()
    member_cases = [
        ('name = "sugarplum-a"', 'name = "other"', 2, "must start with"),
        ("version.workspace = true", 'version = "0.1.0"', 3, "version.workspace"),
        ("license.workspace = true\n", "", 1, "license.workspace"),
        ("[lints]\nworkspace = true\n", "", 1, "inherit the lints"),
        ("libc.workspace = true", 'libc = "0.2"', 20, "inherit `libc`"),
        ("libc.workspace = true", "libc = { workspace = true }", 20, "write `libc.workspace"),
        ("optional = true }", 'features = ["std"] }', 21, "move `objc2`'s `features`"),
        ('features = ["x"]', "default-features = false", 17, "`default-features`"),
        ("libc.workspace = true\n", "libc.workspace = true\n\n", 22, "remove the blank line"),
        ("\n# Why", "# Why", 19, "exactly one blank line"),
        ("libc.workspace = true\n", "zlib.workspace = true\n", 21, "sorted before `zlib`"),
        ("libc.workspace = true\n", "libc.workspace = true\nsugarplum-b.workspace = true\n", 21, "before the external"),
        ("objc2-foundation.workspace = true", 'objc2-foundation = "0.3"', 24, "inherit `objc2-foundation`"),
        ("[target.", "[dependencies.zlib]\nworkspace = true\n\n[target.", 23, "table of its own"),
    ]
    for old, new, line, message in member_cases:
        found = run(member=(old, new))
        assert any(f.startswith(f"crates/a/Cargo.toml:{line}: ") and message in f for f in found), (new, found)
    root_cases = [
        ('sugarplum-a = { path = "crates/a" }\n', "", 4, "declare the workspace crate `sugarplum-a`"),
        ('{ path = "crates/a" }', '{ path = "crates/b" }', 5, "must have `path"),
        ('"crates/group/d" }', '"crates/d" }', 7, 'must have `path = "crates/group/d"`'),
        (', "crates/group/d"]', "]", 2, "add `crates/group/d` to `members`"),
        ('"crates/a", ', "", 2, "add `crates/a` to `members`"),
        ('"crates/group/d"]', '"crates/group/*"]', 2, "instead of the glob `crates/group/*`"),
        ('"crates/a", "crates/a-base"', '"crates/a-base", "crates/a"', 2, "`crates/a` must be sorted before `crates/a-base`"),
        ('sugarplum-group-d = { path = "crates/group/d" }\n', "", 4, "declare the workspace crate `sugarplum-group-d`"),
        ('libc = "0.2"', 'zlib = "0.2"', 10, "sorted before `zlib`"),
        ('\nlibc = "0.2"', 'libc = "0.2"', 8, "exactly one blank line"),
        ('\nlibc = "0.2"', 'sugarplum-c = "1"\n\nlibc = "0.2"', 8, "not a crate"),
    ]
    for old, new, line, message in root_cases:
        found = run(root=(old, new))
        assert any(f.startswith(f"Cargo.toml:{line}: ") and message in f for f in found), (new, found)
    print("self-test ok", file=sys.stderr)


def main():
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    if sys.argv[1:]:
        sys.exit(__doc__)
    violations, count = check(Path(__file__).resolve().parent.parent)
    for violation in violations:
        print(violation)
    print(f"{count} manifests, {len(violations)} violations", file=sys.stderr)
    return 1 if violations else 0


if __name__ == "__main__":
    sys.exit(main())
