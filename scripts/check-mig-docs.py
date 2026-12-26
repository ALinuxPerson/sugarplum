#!/usr/bin/env python3
"""Check that the requests and replies of the sugarplum-skylight-protocol crates are documented in the shape
docs/RUST_STYLE.md sets ("Documentation of Requests and Replies").

Run from anywhere in the repository: python3 scripts/check-mig-docs.py [--staged | --self-test]
Covers `request!`, `reply!`, the types that implement RequestMessage or ReplyMessage by hand, and the
`*_reply` functions of the `replies` modules. The **Reply:** of a request must agree with the reply type it declares.
With --staged it reads the files as they are in Git's index, which is what a commit would have. Prints each violation as
FILE:LINE and exits nonzero if there is one. It only reports; it does not rewrite the docs.
"""

import re
import subprocess
import sys
from pathlib import Path

SOURCE = "crates/skylight-protocol/*/src"
SKIPPED = ("macros.rs", "tests.rs")  # The macros' own examples and patterns, and the tests.
# The labels in their order, and whether each is required.
REQUEST_LABELS = {"Client": False, "Request": False, "Reply": True, "Samples": True}
REPLY_LABELS = {"Layout": True, "Samples": False}
STARTS = {
    "Reply": (re.compile(r"none\b|a status\b|a boolean\b|\[`"), "`none`, `a status`, `a boolean` or a link to the reply"),
    "Samples": (re.compile(r"none\b|\d+\b"), "a number or `none`"),
    "Layout": (re.compile(r"\d+ bytes\b"), "the size, as `40 bytes`"),
}
# The reply types a request may declare for each start of its **Reply:**; a link names the type itself. `none` is what
# the client waits for, and the server may send a status all the same.
DECLARED = {"none": ("()", "NoReply"), "a status": ("()",), "a boolean": ("bool",)}
LABEL = re.compile(r"- \*\*(\w+):\*\*(?: (.*))?$")
REQUEST_SUMMARY = re.compile(r"`(\w+)` \((\d+)\): \S")
REPLY_SUMMARY = re.compile(r"The reply to \[`(\w+)`\](?:\([^)]*\))?: \S")
SHARED_SUMMARY = re.compile(r"The reply of the routines that \S")

ROUTINE = re.compile(r'id: MessageId\((\d+)\), name: "(\w+)"')
REQUEST_MACRO = re.compile(r"\s*(\w+) = (\d+) -> ([^{\n]*[^{\s])")
REPLY_MACRO = re.compile(r"\s*(\w+)\s+for (\w+), (\d+) bytes")
TYPE = re.compile(r"pub (?:struct|enum) (\w+)")
IMPL = re.compile(r"impl(?:<.*?>)? (?:[\w:]+::)?(RequestMessage|ReplyMessage) for (\w+)")
ID = re.compile(r"const ID: \w+ = MessageId\((\d+)\)")
REPLY_TYPE = re.compile(r"^    type Reply = ([^;]+);", re.MULTILINE)
REPLY_FUNCTION = re.compile(r"pub (?:const )?fn (\w+_reply)\(")


def doc_above(lines, index):
    """(the line number the doc of the item at `index` starts at, its lines), past the item's attributes."""
    end = index
    while end and lines[end - 1].strip() and not lines[end - 1].lstrip().startswith("///"):
        if lines[end - 1].rstrip().endswith(("{", "}", ";")):
            return index + 1, []
        end -= 1
    start = end
    while start and lines[start - 1].lstrip().startswith("///"):
        start -= 1
    return (start if start < end else index) + 1, [line.strip()[3:].removeprefix(" ") for line in lines[start:end]]


def items(files):
    """Every request and reply, as dicts, and the violation of each one whose declaration can't be found."""
    found, missing, types, by_hand = [], [], {}, []
    for path, text in files.items():
        if Path(path).name in SKIPPED:
            continue
        lines = text.splitlines()

        def item(kind, name, index, **rest):
            line, doc = doc_above(lines, index)
            return {"kind": kind, "name": name, "path": path, "line": line, "doc": doc, **rest}

        for index, line in enumerate(lines):
            if line.strip() in ("request! {", "reply! {"):
                at = index + 1
                while at < len(lines) and lines[at].lstrip().startswith(("///", "#[")):
                    at += 1
                rest = "\n".join(lines[at : at + 3])
                if line.startswith("request") and (match := REQUEST_MACRO.match(rest)):
                    found.append(item("request", match[1], at, id=int(match[2]), reply=match[3]))
                elif line.startswith("reply") and (match := REPLY_MACRO.match(rest)):
                    found.append(item("reply", match[1], at, request=match[2], size=int(match[3])))
                else:
                    missing.append((path, at + 1, "can't read this declaration: teach scripts/check-mig-docs.py its form"))
            elif match := TYPE.match(line):
                types[match[1]] = item("type", match[1], index)
            elif "/replies" in path and (match := REPLY_FUNCTION.match(line)):
                found.append(item("reply", match[1], index))
            elif match := IMPL.match(line):
                end = lines.index("}", index) if "}" in lines[index:] else len(lines)
                body = "\n".join(lines[index:end])
                by_hand.append((path, index + 1, match[1], match[2], ID.search(body), REPLY_TYPE.search(body)))
    for path, line, trait, name, number, reply in by_hand:
        if name not in types or (trait == "RequestMessage" and not (number and reply)):
            missing.append((path, line, f"can't find `pub struct {name}`, or its id or reply type in the `impl`"))
        elif trait == "RequestMessage":
            found.append({**types[name], "kind": "request", "id": int(number[1]), "reply": reply[1]})
        else:
            found.append({**types[name], "kind": "reply"})
    return found, missing


def split(doc):
    """(the summary, [(line offset, label or None, text)] of the list after it, the line offset of what is left)."""
    at = doc.index("") if "" in doc else len(doc)
    summary, bullets = " ".join(doc[:at]), []
    at += 1
    while at < len(doc) and doc[at]:
        if match := LABEL.match(doc[at]):
            bullets.append((at, match[1], match[2] or ""))
        elif doc[at].startswith("  ") and bullets:
            offset, label, text = bullets[-1]
            bullets[-1] = (offset, label, f"{text} {doc[at].strip()}".strip())
        else:
            bullets.append((at, None, doc[at]))
        at += 1
    return summary, bullets, at


def check_summary(item, summary, routines, requests):
    if item["kind"] == "request":
        apple = routines.get(item["id"], item["name"])
        match = REQUEST_SUMMARY.match(summary)
        if not match or (match[1], int(match[2])) != (apple, item["id"]):
            yield f"start with `` `{apple}` ({item['id']}): `` and what it does"
    elif match := REPLY_SUMMARY.match(summary):
        if match[1] != item.get("request", match[1]) or match[1] not in requests:
            yield f"it is not the reply to `{match[1]}`"
        elif f"[`{item['name']}`]" not in requests[match[1]]:
            yield f"link `{item['name']}` in the **Reply:** of `{match[1]}`"
    elif "request" in item or not SHARED_SUMMARY.match(summary):
        shared = "" if "request" in item else ", or with `The reply of the routines that `"
        yield f"start with ``The reply to [`{item.get('request', 'Request')}`]: `` and what it holds{shared}"


def agrees(text, declared):
    """Whether the text of a **Reply:** is about the reply type the request declares."""
    if match := re.match(r"\[`(\w+)`\]", text):
        return match[1] == declared.partition("<")[0]
    return any(text.startswith(start) and declared in types for start, types in DECLARED.items())


def check_item(item, routines, requests):
    """(line, message) for each violation of one item."""
    line, doc = item["line"], item["doc"]
    if not doc:
        yield line, "it has no documentation"
        return
    summary, bullets, rest = split(doc)
    for message in check_summary(item, summary, routines, requests):
        yield line, message
    labels = REQUEST_LABELS if item["kind"] == "request" else REPLY_LABELS
    order = " ".join(f"**{label}:**" for label in labels)
    seen = []
    for offset, label, text in bullets:
        if label not in labels:
            yield line + offset, f"after the summary comes a list of only {order}, with other text in paragraphs after it"
            continue
        seen.append(label)
        if label in STARTS and not STARTS[label][0].match(text):
            yield line + offset, f"**{label}:** must start with {STARTS[label][1]}"
        elif label == "Reply" and not agrees(text, item["reply"]):
            yield line + offset, f"**Reply:** does not agree with the declared reply, `{item['reply']}`"
        elif label == "Layout" and "size" in item and int(text.split()[0]) != item["size"]:
            yield line + offset, f"**Layout:** says {text.split()[0]} bytes, and `reply!` {item['size']}"
        if not text.endswith("."):
            yield line + offset, f"end **{label}:** with a period"
    if seen != [label for label in labels if label in seen]:
        yield line, f"put each label once, in the order {order}"
    for label, required in labels.items():
        if required and label not in seen:
            yield line, f"**{label}:** is missing"
    for offset in range(rest, len(doc)):
        if LABEL.match(doc[offset]):
            yield line + offset, "keep the labels in one list, right after the summary"


def check(files):
    """Every violation in `files` (path -> text), as `FILE:LINE: message`, and the number of requests and replies."""
    routines = {int(number): name for text in files.values() for number, name in ROUTINE.findall(text)}
    found, violations = items(files)
    requests = {}
    for item in found:
        if item["kind"] == "request":
            bullets = split(item["doc"])[1]
            requests[item["name"]] = next((text for _, label, text in bullets if label == "Reply"), "")
    for item in found:
        for line, message in check_item(item, routines, requests):
            violations.append((item["path"], line, f"`{item['name']}`: {message}"))
    return [f"{path}:{line}: {message}" for path, line, message in sorted(violations)], len(found)


def git(*arguments):
    return subprocess.run(["git", *arguments], check=True, capture_output=True, text=True).stdout


def read(root, staged):
    if staged:
        listed = git("-C", root, "ls-files", "--", f":(glob){SOURCE}/**").splitlines()
        paths = [path for path in listed if path.endswith(".rs")]
        return {path: git("-C", root, "show", f":{path}") for path in paths}
    return {str(path.relative_to(root)): path.read_text() for path in sorted(root.glob(f"{SOURCE}/**/*.rs"))}


SAMPLE_TABLE = 'Routine { id: MessageId(1), name: "GetPIDOf" }, Routine { id: MessageId(2), name: "Flush" },'
SAMPLE = """request! {
    /// `GetPIDOf` (1): a process.
    ///
    /// - **Client:** `SLSGetPIDOf`.
    /// - **Reply:** [`GetPidOfReply`](super::GetPidOfReply), or status 1000
    ///   for none.
    /// - **Samples:** 3.
    ///
    /// More about it.
    #[derive(Copy)]
    GetPidOf = 1 -> GetPidOfReply {
        /// The window.
        wid: WindowId,
    }
}

/// `Flush` (2): draw.
///
/// - **Reply:** none.
/// - **Samples:** none; the layout is from the stub.
#[derive(Clone)]
pub struct Flush {
}

reply! {
    /// The reply to [`GetPidOf`](super::GetPidOf): the process.
    ///
    /// - **Layout:** 40 bytes: a status and the process.
    GetPidOfReply
        for GetPidOf, 40 bytes
}

/// The reply of the routines that return a flag.
///
/// - **Layout:** 40 bytes: a status and the flag.
pub struct FlagReply<R> {
}

/// The reply of the routines that return a word.
///
/// - **Layout:** 40 bytes: a status and the word.
#[must_use]
pub fn word_reply(word: u32) -> Vec<u8> {
}

impl RequestMessage for Flush {
    /// Its number.
    const ID: MessageId = MessageId(2);
    type Reply = ();
}

impl<R: RequestMessage> ReplyMessage for FlagReply<R> {
}
"""


def self_test():
    def run(old="", new=""):
        assert old in SAMPLE, old
        return check({"table.rs": SAMPLE_TABLE, "a/replies.rs": SAMPLE.replace(old, new, 1)})

    assert run() == ([], 5), run()
    cases = [
        ("`GetPIDOf` (1)", "`GetPidOf` (1)", 2, "start with `` `GetPIDOf` (1): ``"),
        ("`GetPIDOf` (1)", "`GetPIDOf` (1, 3 samples)", 2, "start with"),
        ("`Flush` (2)", "`Flush` (3)", 17, "start with"),
        ("    /// - **Samples:** 3.\n", "", 2, "**Samples:** is missing"),
        ("/// - **Reply:** none.\n", "", 17, "**Reply:** is missing"),
        ("**Reply:** none.", "**Reply:** never answered.", 19, "must start with `none`"),
        ("**Samples:** 3", "**Samples:** some", 7, "must start with a number"),
        ("Samples:** 3.", "Samples:** 3", 7, "with a period"),
        ("**Client:**", "**Overlay:**", 4, "a list of only"),
        ("- **Client:** `SLSGetPIDOf`.", "Client: `SLSGetPIDOf`.", 4, "a list of only"),
        ("    /// More about it.", "    /// - **Client:** x.", 9, "in one list"),
        ("/// - **Reply:** none.\n", "/// - **Samples:** 1.\n/// - **Reply:** none.\n", 17, "in the order"),
        ("or status 1000\n", "or\n    ///\n    /// status 1000\n", 5, "with a period"),
        ("The reply to [`GetPidOf`]", "The reply to [`Flush`]", 26, "not the reply to `Flush`"),
        ("The reply to [`GetPidOf`](super::GetPidOf)", "The reply", 26, "start with ``The reply to [`GetPidOf`]"),
        ("[`GetPidOfReply`](super::GetPidOfReply)", "a status", 26, "link `GetPidOfReply`"),
        ("40 bytes: a status and the process", "44 bytes: a status and the process", 28, "says 44 bytes, and `reply!` 40"),
        ("The reply of the routines", "A reply of the routines", 33, "or with `The reply of"),
        ("pub struct Flush {", "struct Flush {", 46, "can't find `pub struct Flush`"),
        ("40 bytes: a status and the word", "a status and the word", 41, "must start with the size"),
        ("GetPidOf = 1 -> GetPidOfReply {", "GetPidOf = 1 {", 11, "can't read this declaration"),
        ("-> GetPidOfReply {", "-> bool {", 5, "the declared reply, `bool`"),
        ("**Reply:** none.", "**Reply:** a boolean.", 19, "the declared reply, `()`"),
        ("    type Reply = ();\n", "", 46, "or its id or reply type"),
        ("///\n/// - **Reply:** none.\n/// - **Samples:** none; the layout is from the stub.\n", "", 17, "is missing"),
    ]
    for old, new, line, message in cases:
        found, _ = run(old, new)
        assert any(f.startswith(f"a/replies.rs:{line}: ") and message in f for f in found), (new, found)
    print("self-test ok", file=sys.stderr)


def main():
    if sys.argv[1:] == ["--self-test"]:
        return self_test()
    if sys.argv[1:] not in ([], ["--staged"]):
        sys.exit(__doc__)
    violations, count = check(read(Path(__file__).resolve().parent.parent, sys.argv[1:] == ["--staged"]))
    for violation in violations:
        print(violation)
    print(f"{count} requests and replies, {len(violations)} violations", file=sys.stderr)
    return 1 if violations or not count else 0


if __name__ == "__main__":
    sys.exit(main())
