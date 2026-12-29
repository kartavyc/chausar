"""Preserve Cargo input timestamps in a fresh archive only for identical paths and bytes.

Run from the new tree, with the previous tree and one or more relative paths.
The caller excludes symlinked previous roots. Do not copy any previous file.
"""
import os
import stat
import sys

def identical(a, b):
    with open(a, "rb") as left, open(b, "rb") as right:
        while True:
            block = left.read(256 * 1024)
            if block != right.read(256 * 1024):
                return False
            if not block:
                return True

def restore(new, old):
    now = os.lstat(new)
    try:
        prior = os.lstat(old)
    except (FileNotFoundError, NotADirectoryError):
        return
    if now.st_mode != prior.st_mode:
        return
    if stat.S_ISDIR(now.st_mode):
        names = os.listdir(new)
        for name in names:
            restore(os.path.join(new, name), os.path.join(old, name))
        # Cargo watches entire directories, including deletions and renames.
        if set(names) != set(os.listdir(old)):
            return
    elif stat.S_ISREG(now.st_mode):
        if now.st_size != prior.st_size or not identical(new, old):
            return
    else:
        return
    os.utime(new, ns=(now.st_atime_ns, prior.st_mtime_ns))

previous = os.path.realpath(sys.argv[1])
for path in sys.argv[2:]:
    # The generated trees start below the root. Skip links in parent directories too.
    old = os.path.join(previous, path)
    parent = os.path.dirname(old)
    if os.path.realpath(parent) == parent:
        restore(path, old)
