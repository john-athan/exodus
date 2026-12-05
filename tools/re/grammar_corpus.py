"""Run grammar.py's walk over every .opju of a directory and summarise where it stops.

Usage: python3 -I grammar_corpus.py <corpus dir> [-v]
"""
import collections
import os
import re
import struct
import sys

sys.path.insert(0, __file__.rsplit('/', 1)[0])
from grammar import Bad, walk  # noqa: E402


def main():
    root = sys.argv[1]
    verbose = '-v' in sys.argv
    ok = 0
    fails = collections.Counter()
    example = {}
    totals = collections.Counter()
    sig = collections.Counter()
    names = sorted(n for n in os.listdir(root) if n.lower().endswith('.opju'))
    for name in names:
        data = open(os.path.join(root, name), 'rb').read()
        try:
            ds, wins, w, notes, folders, params = walk(data, False)
            ok += 1
            sig.update(w.sig)
            totals['windows'] += len(wins)
            totals['notes'] += len(notes)
            totals['folders'] += len(folders)
            if verbose:
                print(f'OK   {name[:60]}: {ds} ds, {len(wins)} windows, {len(notes)} notes')
        except (Bad, IndexError, struct.error, ValueError) as e:
            key = re.sub(r'0x[0-9a-f]+|\d+', 'N', str(e))[:90]
            fails[key] += 1
            example.setdefault(key, f'{name} {e}')
            if verbose:
                print(f'FAIL {name[:60]}: {e}')
    print(f'{ok} of {len(names)} walk to the end of the tree; {dict(totals)}')
    for k, v in sorted(sig.items(), key=lambda x: -x[1])[:40]:
        print(f'   sig {k}: {v}')
    for k, v in fails.most_common():
        print(f'{v:4}  {k}\n        e.g. {example[k][:160]}')


if __name__ == '__main__':
    main()
