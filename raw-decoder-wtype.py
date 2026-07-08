#!/usr/bin/env python3
"""Read keyer output from stdin, type raw dit/dah/char via wtype."""

import subprocess
import sys


def type_text(text):
    try:
        subprocess.run(
            ["wtype", "--", text],
            check=True,
            timeout=0.5,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    except Exception:
        pass


def main():
    for line in sys.stdin:
        e = line.strip()
        if e == "dit":
            type_text(".")
        elif e == "dah":
            type_text("-")
        elif e == "char":
            type_text(" ")


if __name__ == "__main__":
    main()
