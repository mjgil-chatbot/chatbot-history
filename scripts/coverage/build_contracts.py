#!/usr/bin/env python3
"""Run explicit locked release build/dependency/doc contracts through MCP."""
import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

import native


def collect_metadata(directory, env):
    command = ['cargo', 'metadata', '--locked', '--format-version', '1', '--no-deps']
    started = time.monotonic()
    with (directory / 'metadata.json').open('wb') as output, (directory / 'metadata.log').open('wb') as errors:
        result = subprocess.run(command, env=env, stdout=output, stderr=errors)
    receipt = {'label': 'metadata', 'command': command, 'exit_code': result.returncode,
               'elapsed_seconds': time.monotonic() - started}
    (directory / 'metadata-step.json').write_text(json.dumps(receipt, indent=2) + '\n')
    print(json.dumps(receipt), flush=True)
    return receipt


def consumer_proof(metadata):
    members = set(metadata['workspace_members'])
    packages = {package['name']: package for package in metadata['packages'] if package['id'] in members}
    if not {'ai-history-cli', 'ai-history-testkit', 'ai-history-snapshot'} <= packages.keys():
        raise RuntimeError('required workspace roots are absent from Cargo metadata')
    features = {name: package['features'] for name, package in packages.items()}
    if any(features.values()):
        raise RuntimeError('workspace features changed; extend the measured matrix before certification')
    visited = set()
    pending = ['ai-history-cli']
    while pending:
        name = pending.pop()
        if name in visited:
            continue
        visited.add(name)
        for dependency in packages[name]['dependencies']:
            if dependency['kind'] in [None, 'normal'] and dependency['name'] in packages:
                pending.append(dependency['name'])
    incoming = [{'from': package['name'], 'kind': dependency['kind'],
                 'target': dependency['target'], 'optional': dependency['optional']}
                for package in packages.values() for dependency in package['dependencies']
                if dependency['name'] == 'ai-history-testkit']
    if 'ai-history-testkit' in visited or any(edge['kind'] in [None, 'normal'] for edge in incoming):
        raise RuntimeError('testkit has a runtime consumer; do not classify it as verification')
    if not any(edge['from'] == 'ai-history-snapshot' and edge['kind'] == 'dev' for edge in incoming):
        raise RuntimeError('expected snapshot test-only consumer was not found')
    if not any(target['name'] == 'ai-history' and 'bin' in target['kind']
               for target in packages['ai-history-cli']['targets']):
        raise RuntimeError('shipped ai-history binary is absent from metadata')
    return {'scope': 'all workspace dependency edges; conservative normal closure from shipped CLI',
            'workspace_packages': sorted(packages), 'workspace_features': features, 'runtime_closure': sorted(visited),
            'testkit_incoming': incoming, 'testkit_is_verification_only': True}


def command_matrix(packages):
    commands = [
        ('workspace-check', ['cargo', 'check', '--release', '--locked', '--workspace']),
        ('workspace-docs', ['cargo', 'doc', '--release', '--locked', '--workspace', '--no-deps']),
        ('workspace-doctests', ['cargo', 'test', '--release', '--locked', '--workspace', '--doc', '--', '--test-threads=1']),
    ]
    for name in packages:
        if not re.fullmatch(r'[A-Za-z0-9_-]+', name):
            raise RuntimeError('unsafe package label in metadata')
        commands.append(('check-' + name, ['cargo', 'check', '--release', '--locked', '-p', name]))
    return commands


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--run-id', required=True)
    parser.add_argument('--target-dir', type=Path, default=Path('target/coverage-2026-10-25/store-tests'))
    args = parser.parse_args()
    if os.environ.get('COVERAGE_VIA_LIGHTWEIGHT_MCP') != '1':
        parser.error('all builds/tests must run through scripts/coverage/mcp.py')
    if not re.fullmatch(r'[A-Za-z0-9_-]+', args.run_id):
        parser.error('invalid run identifier')
    root = Path.cwd().resolve()
    artifacts = root / 'target/coverage-2026-10-25'
    target = args.target_dir.resolve()
    if not target.is_relative_to(artifacts) or target == artifacts:
        parser.error('target must be isolated beneath this repository coverage artifacts')
    directory = artifacts / 'build-contracts' / args.run_id
    directory.mkdir(parents=True, exist_ok=False)
    native.require_toolchain(root)
    env = os.environ.copy()
    for variable in ['CARGO_ENCODED_RUSTFLAGS', 'LLVM_PROFILE_FILE', 'CARGO_LLVM_COV_TARGET_DIR']:
        env.pop(variable, None)
    env.update({'RUSTC_WRAPPER': '', 'RUSTC_WORKSPACE_WRAPPER': '', 'RUSTFLAGS': '',
                'CARGO_INCREMENTAL': '0', 'CARGO_BUILD_JOBS': '1', 'CARGO_TARGET_DIR': str(target)})
    identity = {'head': subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip(),
                'diff_sha256': hashlib.sha256(subprocess.check_output(['git', 'diff', 'HEAD', '--binary'])).hexdigest(),
                'driver_sha256': hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
                'cargo_lock_sha256': hashlib.sha256((root / 'Cargo.lock').read_bytes()).hexdigest(),
                'toolchain': native.TOOLCHAIN,
                'environment': {key: env[key] for key in ['RUSTC_WRAPPER', 'RUSTC_WORKSPACE_WRAPPER',
                                'RUSTFLAGS', 'CARGO_INCREMENTAL', 'CARGO_BUILD_JOBS', 'CARGO_TARGET_DIR']}}
    (directory / 'source.json').write_text(json.dumps(identity, indent=2) + '\n')
    metadata_receipt = collect_metadata(directory, env)
    receipts = [metadata_receipt]
    if metadata_receipt['exit_code']:
        return metadata_receipt['exit_code']
    metadata = json.loads((directory / 'metadata.json').read_text())
    proof = consumer_proof(metadata)
    (directory / 'consumer-proof.json').write_text(json.dumps(proof, indent=2) + '\n')
    commands = command_matrix(proof['workspace_packages'])
    (directory / 'command-plan.json').write_text(json.dumps(commands, indent=2) + '\n')
    for label, command in commands:
        code = native.run_step(directory, label, command, env)
        receipts.append(json.loads((directory / (label + '.json')).read_text()))
        if code:
            (directory / 'summary.json').write_text(json.dumps({'status': 'fail', 'checks': receipts}, indent=2) + '\n')
            return code
    (directory / 'summary.json').write_text(json.dumps({'status': 'pass', 'checks': receipts,
                                                       'consumer_proof': 'consumer-proof.json'}, indent=2) + '\n')
    return 0


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, KeyError, ValueError, RuntimeError, subprocess.CalledProcessError) as error:
        print(str(error), file=sys.stderr)
        sys.exit(2)
