#!/usr/bin/env python3
"""Choose the keyboard layout of the apps on Apple's SkyLight, by writing com.apple.HIToolbox.plist.

Usage:
  sugarplum-vm-keyboard-layout.py LAYOUT PREFERENCES_DIR
  sugarplum-vm-keyboard-layout.py --self-test

LAYOUT is an XKB name as SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT has it, `layout` or `layout:variant`. PREFERENCES_DIR is the user's
Library/Preferences in the prefix; apple_skylight_keyboard_layout in sugarplum-vm-apple-skylight.sh checks that it is. HIToolbox
reads the file when an app starts. It is replaced whatever the layout, `us` too, so that none stays from an earlier run. A
layout that is not in the table gives a warning and US, and an unknown variant a warning and its plain layout. Stdlib only.
"""
import argparse
import os
import plistlib
import sys
import tempfile
from pathlib import Path

FILE = "com.apple.HIToolbox.plist"
SOURCE = "com.apple.keylayout."
# XKB name: the name and number in the index of Big Sur's AppleKeyboardLayouts-L.dat, and the input source's id.
LAYOUTS = {
    "us": ("U.S.", 0, "US"),
    "us:dvorak": ("Dvorak", 16300, "Dvorak"),
    "us:colemak": ("Colemak", 12825, "Colemak"),
    "us:intl": ("USInternational-PC", 15000, "USInternational-PC"),
    "gb": ("British", 2, "British"),
    "de": ("German", 3, "German"),
    "de:nodeadkeys": ("German", 3, "German"),
    "fr": ("French", 1, "French"),
    "es": ("Spanish - ISO", 87, "Spanish-ISO"),
    "it": ("Italian - Pro", 223, "Italian-Pro"),
    "pt": ("Portuguese", 10, "Portuguese"),
    "br": ("Brazilian-ABNT2", 128, "Brazilian-ABNT2"),
    "ch": ("Swiss German", 19, "SwissGerman"),
    "ch:fr": ("Swiss French", 18, "SwissFrench"),
    "be": ("Belgian", 6, "Belgian"),
    "nl": ("Dutch", 26, "Dutch"),
    "se": ("Swedish - Pro", 7, "Swedish-Pro"),
    "no": ("Norwegian", 12, "Norwegian"),
    "dk": ("Danish", 9, "Danish"),
    "fi": ("Finnish", 17, "Finnish"),
    "pl": ("Polish Pro", 30788, "PolishPro"),
    "cz": ("Czech", 30776, "Czech"),
    "hu": ("Hungarian", 30763, "Hungarian"),
    "ru": ("Russian", 19456, "Russian"),
}


def choose(layout):
    """The entry for an XKB name, and a warning or None."""
    if layout in LAYOUTS:
        return LAYOUTS[layout], None
    plain = layout.partition(":")[0]
    used = plain if plain in LAYOUTS else "us"
    return LAYOUTS[used], "no Mac keyboard layout is known for %r, using %s" % (layout, LAYOUTS[used][0])


def preferences(entry):
    name, number, source = entry
    # HIToolbox ignores an entry that does not have exactly these three keys.
    chosen = [{"InputSourceKind": "Keyboard Layout", "KeyboardLayout ID": number, "KeyboardLayout Name": name}]
    return {
        "AppleEnabledInputSources": chosen,
        "AppleSelectedInputSources": chosen,
        "AppleInputSourceHistory": chosen,
        "AppleCurrentKeyboardLayoutInputSourceID": SOURCE + source,
    }


def write(entry, directory):
    """Replace the file in one step: a run that is stopped leaves the old one or the new one."""
    descriptor, temporary = tempfile.mkstemp(prefix=".%s." % FILE, dir=directory)
    try:
        with os.fdopen(descriptor, "wb") as out:
            plistlib.dump(preferences(entry), out, fmt=plistlib.FMT_BINARY)
        os.replace(temporary, Path(directory) / FILE)
    except BaseException:
        os.unlink(temporary)
        raise


def self_test():
    with tempfile.TemporaryDirectory() as directory:
        path = Path(directory) / FILE
        for layout, entry in LAYOUTS.items():
            assert choose(layout) == (entry, None), layout
            write(entry, directory)
            data = path.read_bytes()
            assert data.startswith(b"bplist00"), layout
            assert plistlib.loads(data) == preferences(entry), layout
        assert os.listdir(directory) == [FILE], "a temporary file is left"
        # The US layout replaces the one of an earlier run.
        write(LAYOUTS["de"], directory)
        write(LAYOUTS["us"], directory)
        us = {"InputSourceKind": "Keyboard Layout", "KeyboardLayout ID": 0, "KeyboardLayout Name": "U.S."}
        assert plistlib.loads(path.read_bytes()) == {
            "AppleEnabledInputSources": [us],
            "AppleSelectedInputSources": [us],
            "AppleInputSourceHistory": [us],
            "AppleCurrentKeyboardLayoutInputSourceID": "com.apple.keylayout.US",
        }
        # A link is replaced and not followed.
        target = Path(directory) / "target"
        target.write_bytes(b"untouched")
        path.unlink()
        path.symlink_to(target)
        write(LAYOUTS["de"], directory)
        assert not path.is_symlink() and target.read_bytes() == b"untouched"
    for layout, used in (("de:foo", "de"), ("ch:foo", "ch"), ("xx", "us"), ("xx:dvorak", "us"), ("", "us"), ("DE", "us")):
        entry, warning = choose(layout)
        assert entry == LAYOUTS[used] and warning and LAYOUTS[used][0] in warning, layout
    # One number and one input source for each layout.
    layouts = set(LAYOUTS.values())
    assert len(layouts) == len({number for _, number, _ in layouts}) == len({source for _, _, source in layouts})
    print("keyboard layout: ok")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("layout", nargs="?")
    ap.add_argument("directory", nargs="?", type=Path)
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()
    if args.self_test:
        self_test()
        return
    if args.directory is None:
        ap.error("LAYOUT and PREFERENCES_DIR are needed")
    entry, warning = choose(args.layout)
    if warning:
        print("WARNING: " + warning, file=sys.stderr)
    write(entry, args.directory)
    print("KEYBOARD_LAYOUT layout=%s source=%s%s" % (args.layout, SOURCE, entry[2]))


if __name__ == "__main__":
    main()
