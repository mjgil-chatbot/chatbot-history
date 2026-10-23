#!/usr/bin/env python3
"""Repository CI contract; execute only inside the configured lightweight MCP builder."""
import argparse
import ast
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
from pathlib import Path

import gate
import native

ARTIFACTS = Path('target/coverage-2026-10-25')


def command_plan(identifier, prove_failures):
    steps = [
        ('rustfmt-component', ['rustup', 'component', 'add', 'rustfmt', '--toolchain', native.TOOLCHAIN]),
        ('format', ['cargo', 'fmt', '--all', '--check']),
        ('syntax', [sys.executable, 'scripts/coverage/ci.py', 'static']),
        ('foundation', [sys.executable, '-m', 'unittest', 'discover', '-s', 'scripts/coverage', '-p', 'test_*.py', '-v']),
        ('build-contracts', [sys.executable, 'scripts/coverage/build_contracts.py', '--run-id', identifier]),
        ('coverage-tools', [sys.executable, 'scripts/coverage/native.py', 'bootstrap']),
        ('native', [sys.executable, 'scripts/coverage/native.py', 'collect', '--run-id', identifier,
                    '--target-dir', str(ARTIFACTS / 'baseline-001')]),
        ('reports', [sys.executable, 'scripts/coverage/ci.py', 'verify', '--run-id', identifier]),
    ]
    if prove_failures:
        steps.append(('native-failure-proof', [sys.executable, 'scripts/coverage/prove_native_failures.py',
                                              '--fixture-id', identifier + '-negative']))
    return steps


def run_pipeline(directory, steps, env, runner=native.run_step):
    receipts = []
    status = 'fail'
    error = None
    try:
        for label, command in steps:
            code = runner(directory, label, command, env)
            receipts.append({'label': label, 'command': command, 'exit_code': code})
            if code:
                return code
        status = 'pass'
        return 0
    except Exception as failure:
        error = str(failure)
        raise
    finally:
        (directory / 'summary.json').write_text(json.dumps({
            'status': status, 'checks': receipts, 'error': error}, indent=2) + '\n')


def static_checks(root):
    names = subprocess.check_output(['git', 'ls-files', '--cached', '--others', '--exclude-standard', '-z'], text=True)
    for name in set(names.split('\0')) - {''}:
        path = root / name
        if path.suffix == '.py':
            ast.parse(path.read_text(), filename=name)
        if path.suffix == '.sh' or name == '.githooks/pre-commit':
            if not os.access(path, os.X_OK):
                raise RuntimeError('shell script is not executable: ' + name)
            subprocess.run(['bash', '-n', str(path)], check=True)
    subprocess.run(['git', 'diff', '--check'], check=True)
    print('Python AST, executable Bash syntax and Git whitespace checks passed')


def verify_reports(root, identifier):
    directory = root / ARTIFACTS / 'runs' / identifier
    manifest = json.loads((root / 'docs/coverage-source-inventory-2026-10-25.json').read_text())
    report = json.loads((directory / 'coverage.json').read_text())
    for label in ['suite', 'json', 'lcov', 'native-gate']:
        if json.loads((directory / (label + '.json')).read_text())['exit_code'] != 0:
            raise RuntimeError('required native operation did not pass: ' + label)
    result = gate.evaluate(root, manifest, report, 0, 91)
    if result['errors']:
        raise RuntimeError(json.dumps(result))
    if result != json.loads((directory / 'production-gate.json').read_text()):
        raise RuntimeError('persisted production result differs from current sources')
    files = [entry for datum in report['data'] for entry in datum['files']]
    if not files or any(not Path(entry['filename']).is_relative_to(root) for entry in files):
        raise RuntimeError('native mappings escaped this workspace; reject contaminated cache')
    lines = report['data'][0]['totals']['lines']
    lcov = (directory / 'coverage.lcov').read_text()
    for field, metric in [('LF', 'count'), ('LH', 'covered')]:
        if sum(map(int, re.findall(r'^' + field + r':(\d+)$', lcov, re.M))) != lines[metric]:
            raise RuntimeError('JSON and LCOV totals differ')
    if lines['covered'] * 100 < 91 * lines['count']:
        raise RuntimeError('native line coverage is below 91%')
    summaries = re.findall(r'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out',
                           (directory / 'suite.log').read_text())
    if not summaries or any(any(int(value) for value in row[1:]) for row in summaries):
        raise RuntimeError('full suite has failed, ignored or filtered tests')
    raw = root / ARTIFACTS / 'ci' / identifier / 'raw-profiles'
    raw.mkdir(parents=True, exist_ok=False)
    profiles = list((root / ARTIFACTS / 'baseline-001').rglob('*.profraw'))
    if not profiles:
        raise RuntimeError('successful collection retained no raw profiles')
    for index, profile in enumerate(profiles):
        shutil.copy2(profile, raw / (str(index) + '-' + profile.name))
    summary = {'status': 'pass', 'native_lines': lines, 'production_totals': result['production_totals'],
               'tests_passed': sum(int(row[0]) for row in summaries), 'test_binaries': len(summaries),
               'outside_workspace_mappings': 0, 'raw_profiles_archived': len(profiles),
               'reports': {name: hashlib.sha256((directory / name).read_bytes()).hexdigest()
                           for name in ['coverage.json', 'coverage.lcov']}}
    (directory / 'ci-verification.json').write_text(json.dumps(summary, indent=2) + '\n')
    print(json.dumps(summary, indent=2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action', choices=['run', 'static', 'verify'])
    parser.add_argument('--run-id')
    parser.add_argument('--prove-failures', action='store_true')
    args = parser.parse_args()
    if os.environ.get('COVERAGE_VIA_LIGHTWEIGHT_MCP') != '1':
        parser.error('execute through scripts/coverage/mcp.py; direct host builds are forbidden')
    root = Path.cwd().resolve()
    if args.action == 'static':
        static_checks(root)
        return 0
    if not args.run_id or not re.fullmatch(r'[A-Za-z0-9_-]+', args.run_id):
        parser.error('a safe unique --run-id is required')
    native.require_toolchain(root)
    if args.action == 'verify':
        verify_reports(root, args.run_id)
        return 0
    directory = root / ARTIFACTS / 'ci' / args.run_id
    directory.mkdir(parents=True, exist_ok=False)
    identity = {'head': subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip(),
                'diff_sha256': hashlib.sha256(subprocess.check_output(['git', 'diff', 'HEAD', '--binary'])).hexdigest(),
                'inventory_sha256': hashlib.sha256((root / 'docs/coverage-source-inventory-2026-10-25.json').read_bytes()).hexdigest(),
                'rust_toolchain': native.TOOLCHAIN, 'cargo_llvm_cov': native.COVERAGE_VERSION,
                'platform': platform.platform(), 'machine': platform.machine(),
                'sibling_bootstrap': 'Cargo metadata proves all path dependencies are within this workspace'}
    (directory / 'source.json').write_text(json.dumps(identity, indent=2) + '\n')
    steps = command_plan(args.run_id, args.prove_failures)
    (directory / 'command-plan.json').write_text(json.dumps(steps, indent=2) + '\n')
    env = os.environ.copy()
    env.update(RUSTC_WRAPPER='', RUSTC_WORKSPACE_WRAPPER='', CARGO_BUILD_JOBS='1', CARGO_INCREMENTAL='0')
    return run_pipeline(directory, steps, env)


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as error:
        print(str(error), file=sys.stderr)
        sys.exit(2)
