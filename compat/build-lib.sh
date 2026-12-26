# Sourced by the build scripts of compat/: checks their directory arguments and the programs they build.
# shellcheck shell=bash

compat_die() { echo "ERROR: $*" >&2; exit 1; }

# The absolute path of the output directory DIR, which is created. Each script writes and removes only its own part of it.
compat_out() { # DIR
    [[ -n $1 ]] || compat_die 'the output directory is empty'
    local dir
    mkdir -p "$1" || compat_die "cannot create the output directory $1"
    dir=$(cd "$1" && pwd -P) || compat_die "cannot open the output directory $1"
    [[ $dir != / ]] || compat_die 'the output directory is /'
    printf '%s\n' "$dir"
}

# The absolute path of DIR, the root of the files extracted from Big Sur, which must exist.
compat_root() { # DIR
    [[ -n $1 ]] || compat_die 'the directory of the extracted Big Sur files is empty'
    [[ -d $1 ]] || compat_die "there is no directory $1 with extracted Big Sur files"
    (cd "$1" && pwd -P)
}

# Darling's dyld fails on chained fixups, so every program must have the old kind.
compat_check_fixups() { # FILE...
    local file commands
    for file in "$@"; do
        commands=$(otool -l "$file") || compat_die "otool cannot read $file"
        [[ $commands != *LC_DYLD_CHAINED_FIXUPS* ]] || compat_die "LC_DYLD_CHAINED_FIXUPS present in $file"
        [[ $commands == *LC_DYLD_INFO_ONLY* ]] || compat_die "LC_DYLD_INFO_ONLY missing in $file"
    done
}
