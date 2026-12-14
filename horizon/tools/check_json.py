#!/usr/bin/env python3
"""Parses every .json under horizon/assets and horizon/data; exits 1 if any fails.

Run with `python3 -I horizon/tools/check_json.py`.
"""
import json
import os
import sys

HORIZON = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def main():
    bad, n = [], 0
    for top in ("assets", "data"):
        for dirpath, dirnames, filenames in os.walk(os.path.join(HORIZON, top)):
            dirnames.sort()
            for f in sorted(filenames):
                if not f.endswith(".json"):
                    continue
                p = os.path.join(dirpath, f)
                n += 1
                try:
                    with open(p, encoding="utf-8") as fh:
                        json.load(fh)
                except (ValueError, UnicodeDecodeError) as e:
                    bad.append("%s: %s" % (os.path.relpath(p, HORIZON), e))
    for b in bad:
        print("bad:", b)
    print("%d JSON files, %d bad" % (n, len(bad)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
