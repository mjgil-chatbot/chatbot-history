#!/usr/bin/env python3
"""Capture an argv command inside the lightweight MCP builder."""
import json
import os
import subprocess
import sys
import time
from pathlib import Path


def main():
    if os.environ.get('COVERAGE_VIA_LIGHTWEIGHT_MCP') != '1':
        raise SystemExit('Use scripts/coverage/mcp.py to execute commands through lightweight-mcp')
    base = Path(sys.argv[1])
    argv = sys.argv[2:]
    base.parent.mkdir(parents=True, exist_ok=True)
    started = time.monotonic()
    with base.with_suffix('.log').open('wb') as log:
        try:
            code = subprocess.run(argv, stdout=log, stderr=subprocess.STDOUT).returncode
        except OSError as error:
            log.write((str(error) + '\n').encode())
            code = 127
    receipt = {'command': argv, 'cwd': str(Path.cwd()), 'exit_code': code,
               'elapsed_seconds': time.monotonic() - started}
    base.with_suffix('.command.json').write_text(json.dumps(receipt, indent=2) + '\n')
    print(json.dumps(receipt))
    with base.with_suffix('.log').open('rb') as log:
        log.seek(max(0, log.seek(0, 2) - 6000))
        print(log.read().decode(errors='replace'))
    return code if code >= 0 else 128 - code


if __name__ == '__main__':
    sys.exit(main())
