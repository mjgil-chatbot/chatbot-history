#!/usr/bin/env python3
"""Record Cargo measurement commands and reject unlocked or nonrelease compilation."""
import json
import os
import sys
from pathlib import Path


def main():
    original = sys.argv[1:]
    args = original.copy()
    if args and args[0] in ['build', 'check', 'clippy', 'doc', 'rustc', 'rustdoc', 'test']:
        if any(arg in ['--profile', '--debug'] or arg.startswith('--profile=') for arg in args):
            raise SystemExit('coverage adapter rejects explicit profile overrides')
        if '--release' not in args or '--locked' not in args:
            raise SystemExit('coverage adapter requires explicit --release and --locked')
    cargo = os.environ['COVERAGE_REAL_CARGO']
    with Path(os.environ['COVERAGE_CARGO_LOG']).open('a') as log:
        log.write(json.dumps({'original': original, 'executed': [cargo, *args]}) + '\n')
    os.execv(cargo, [cargo, *args])


if __name__ == '__main__':
    main()
