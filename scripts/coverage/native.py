#!/usr/bin/env python3
"""Bootstrap pinned native tools, collect once, and export/gate the same profiles."""
import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time
import tomllib
from pathlib import Path

import gate

TOOLCHAIN = '1.94.1'
COVERAGE_VERSION = '0.9.1'


def run_step(directory, label, argv, env):
    started = time.monotonic()
    with (directory / (label + '.log')).open('wb') as log:
        result = subprocess.run(argv, env=env, stdout=log, stderr=subprocess.STDOUT)
    receipt = {'label': label, 'command': argv, 'exit_code': result.returncode,
               'elapsed_seconds': time.monotonic() - started}
    (directory / (label + '.json')).write_text(json.dumps(receipt, indent=2) + '\n')
    print(json.dumps(receipt), flush=True)
    if result.returncode:
        print((directory / (label + '.log')).read_text()[-6000:], flush=True)
    return result.returncode


def require_toolchain(root):
    declared = tomllib.loads((root / 'rust-toolchain.toml').read_text())['toolchain']['channel']
    actual = subprocess.check_output(['rustc', '--version'], text=True).split()[1]
    if declared != TOOLCHAIN or actual != TOOLCHAIN:
        raise RuntimeError(f'expected declared/active Rust {TOOLCHAIN}; got {declared}/{actual}')


def base_environment():
    env = os.environ.copy()
    for variable in ['RUSTFLAGS', 'CARGO_ENCODED_RUSTFLAGS', 'LLVM_PROFILE_FILE', 'CARGO_LLVM_COV_TARGET_DIR']:
        env.pop(variable, None)
    env.update({'RUSTC_WRAPPER': '', 'RUSTC_WORKSPACE_WRAPPER': '', 'CARGO_INCREMENTAL': '0',
                'CARGO_PROFILE_RELEASE_DEBUG': '1', 'CARGO_BUILD_JOBS': '1'})
    return env


def check_tools(artifacts, env):
    tools = artifacts / 'tools'
    env.update({'LLVM_COV': str(tools / 'llvm/bin/llvm-cov'),
                'LLVM_PROFDATA': str(tools / 'llvm/bin/llvm-profdata'),
                'LD_LIBRARY_PATH': str(tools / 'llvm/lib')})
    output = subprocess.check_output([str(tools / 'bin/cargo-llvm-cov'),
                                      'llvm-cov', '--version'], text=True, env=env).strip()
    if output != 'cargo-llvm-cov ' + COVERAGE_VERSION:
        raise RuntimeError('unexpected coverage tool version: ' + output)
    for variable in ['LLVM_COV', 'LLVM_PROFDATA']:
        subprocess.run([env[variable], '--version'], check=True, env=env)
    for entry in json.loads((tools / 'llvm/manifest.json').read_text()):
        path = Path(entry['path'])
        if not path.is_absolute():
            path = Path(__file__).resolve().parents[2] / path
        if hashlib.sha256(path.read_bytes()).hexdigest() != entry['sha256']:
            raise RuntimeError('retained LLVM tool hash changed: ' + entry['path'])
    return env


def bootstrap(root, artifacts):
    env = base_environment()
    tools = artifacts / 'tools'
    tools.mkdir(parents=True, exist_ok=True)
    receipts = artifacts / 'bootstrap'
    receipts.mkdir(exist_ok=True)
    cargo_llvm_cov = tools / 'bin/cargo-llvm-cov'
    if not cargo_llvm_cov.exists():
        env['CARGO_TARGET_DIR'] = str(artifacts / 'install-target')
        command = ['cargo', 'install', 'cargo-llvm-cov', '--version', COVERAGE_VERSION,
                   '--locked', '--profile', 'release', '--root', str(tools)]
        code = run_step(receipts, 'install-cargo-llvm-cov', command, env)
        if code:
            return code
    llvm = tools / 'llvm'
    if not (llvm / 'manifest.json').is_file():
        code = run_step(receipts, 'install-llvm', ['rustup', 'component', 'add',
                        'llvm-tools-preview', '--toolchain', TOOLCHAIN], env)
        if code:
            return code
        sysroot = Path(subprocess.check_output(['rustc', '--print', 'sysroot'], text=True).strip())
        host = subprocess.check_output(['rustc', '-vV'], text=True)
        triple = re.search(r'^host: (.+)$', host, re.M).group(1)
        (llvm / 'bin').mkdir(parents=True, exist_ok=True)
        (llvm / 'lib').mkdir(exist_ok=True)
        for name in ['llvm-cov', 'llvm-profdata']:
            source = sysroot / 'lib/rustlib' / triple / 'bin' / name
            shutil.copy2(source, llvm / 'bin' / name)
            dependencies = subprocess.check_output(['ldd', str(source)], text=True)
            for dependency in map(Path, re.findall(r'=> (/\S+)', dependencies)):
                if dependency.is_relative_to(sysroot):
                    shutil.copy2(dependency, llvm / 'lib' / dependency.name)
        manifest = [{'path': str(path), 'sha256': hashlib.sha256(path.read_bytes()).hexdigest()}
                    for path in sorted(llvm.rglob('*')) if path.is_file()]
        (llvm / 'manifest.json').write_text(json.dumps(manifest, indent=2) + '\n')
    check_tools(artifacts, env)
    return 0


def measurement_environment(artifacts, directory, target):
    env = check_tools(artifacts, base_environment())
    adapter = directory / 'cargo-adapter'
    adapter.mkdir()
    shutil.copy2(Path(__file__).with_name('cargo_adapter.py'), adapter / 'cargo')
    (adapter / 'cargo').chmod(0o755)
    env.update({'COVERAGE_REAL_CARGO': shutil.which('cargo'),
                'COVERAGE_CARGO_LOG': str(directory / 'cargo-invocations.jsonl'),
                'CARGO_TARGET_DIR': str(target), 'CARGO_LLVM_COV_TARGET_DIR': str(target),
                'PATH': str(adapter) + ':' + str(artifacts / 'tools/bin') + ':' + env['PATH']})
    public = {key: env[key] for key in ['RUSTC_WRAPPER', 'RUSTC_WORKSPACE_WRAPPER',
              'CARGO_INCREMENTAL', 'CARGO_PROFILE_RELEASE_DEBUG', 'CARGO_BUILD_JOBS',
              'CARGO_TARGET_DIR', 'CARGO_LLVM_COV_TARGET_DIR', 'LLVM_COV', 'LLVM_PROFDATA']}
    (directory / 'environment.json').write_text(json.dumps(public, indent=2) + '\n')
    return env


def collect(root, artifacts, identifier, target):
    directory = artifacts / 'runs' / identifier
    directory.mkdir(parents=True, exist_ok=False)
    target = target or directory / 'target'
    target = target.resolve()
    if not target.is_relative_to(artifacts) or target == artifacts:
        raise RuntimeError('target must be an isolated directory beneath this repository artifacts root')
    archive = directory / 'previous-profiles'
    previous = list(target.rglob('*.profraw'))
    if previous:
        for source in previous:
            destination = archive / source.relative_to(target)
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.move(source, destination)
    (directory / 'profile-reset.json').write_text(json.dumps({
        'archived_raw_profiles': len(previous), 'remaining_raw_profiles': len(list(target.rglob('*.profraw')))
    }, indent=2) + '\n')
    env = measurement_environment(artifacts, directory, target)
    identity = {'head': subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip(),
                'diff_sha256': hashlib.sha256(subprocess.check_output(['git', 'diff', 'HEAD', '--binary'])).hexdigest(),
                'toolchain': TOOLCHAIN, 'cargo_llvm_cov': COVERAGE_VERSION}
    inventory_bytes = (root / 'docs/coverage-source-inventory-2026-10-25.json').read_bytes()
    (directory / 'source-inventory.json').write_bytes(inventory_bytes)
    identity['inventory_sha256'] = hashlib.sha256(inventory_bytes).hexdigest()
    (directory / 'source.json').write_text(json.dumps(identity, indent=2) + '\n')
    suite = run_step(directory, 'suite', ['cargo', 'llvm-cov', '--release', '--locked',
                     '--workspace', '--bins', '--tests', '--no-report', '--', '--test-threads=1'], env)
    report_exits = []
    for format_name, suffix in [('json', 'json'), ('lcov', 'lcov')]:
        command = ['cargo', 'llvm-cov', 'report', '--release', '--locked', '--' + format_name,
                   '--output-path', str(directory / ('coverage.' + suffix))]
        report_exits.append(run_step(directory, format_name, command, env))
    native_gate = run_step(directory, 'native-gate', ['cargo', 'llvm-cov', 'report',
                           '--release', '--locked', '--fail-under-lines', '91'], env)
    if any(report_exits):
        return suite or next(code for code in report_exits if code)
    manifest = json.loads(inventory_bytes)
    report = json.loads((directory / 'coverage.json').read_text())
    result = gate.evaluate(root, manifest, report, suite, 91)
    if (root / 'docs/coverage-source-inventory-2026-10-25.json').read_bytes() != inventory_bytes:
        result['errors'].append('source inventory changed during collection')
        result['status'] = 'fail'
    (directory / 'production-gate.json').write_text(json.dumps(result, indent=2) + '\n')
    print(json.dumps(result), flush=True)
    return suite or native_gate or (1 if result['errors'] else 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--artifacts', type=Path, default=Path('target/coverage-2026-10-25'))
    commands = parser.add_subparsers(dest='action', required=True)
    commands.add_parser('bootstrap')
    collection = commands.add_parser('collect')
    collection.add_argument('--run-id', required=True)
    collection.add_argument('--target-dir', type=Path)
    args = parser.parse_args()
    if os.environ.get('COVERAGE_VIA_LIGHTWEIGHT_MCP') != '1':
        parser.error('execute through scripts/coverage/mcp.py; all builds and tests require lightweight-mcp')
    root = Path.cwd().resolve()
    artifacts = args.artifacts.resolve()
    if not artifacts.is_relative_to(root / 'target'):
        parser.error('artifacts must be isolated beneath this repository target directory')
    require_toolchain(root)
    if args.action == 'bootstrap':
        return bootstrap(root, artifacts)
    if not re.fullmatch(r'[A-Za-z0-9_-]+', args.run_id):
        parser.error('invalid run identifier')
    return collect(root, artifacts, args.run_id, args.target_dir)


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, KeyError, ValueError, RuntimeError, subprocess.CalledProcessError) as error:
        print(str(error), file=sys.stderr)
        sys.exit(2)
