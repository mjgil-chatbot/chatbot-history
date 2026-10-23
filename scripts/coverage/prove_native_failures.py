"""Exercise actual failed-test and low-coverage gates in a workspace copy."""
import argparse
import json
import os
import re
import shutil
import subprocess
from pathlib import Path

import native


def purge_workspace_artifacts(target, metadata):
    """Keep registry cache, remove every workspace target from the copied cache."""
    members = set(metadata['workspace_members'])
    packages = [package for package in metadata['packages'] if package['id'] in members]
    names = {target['name'] for package in packages for target in package['targets']}
    names |= {name.replace('-', '_') for name in names}
    package_names = {package['name'] for package in packages}
    removed = []

    def discard(path):
        removed.append(str(path.relative_to(target)))
        if path.is_dir():
            shutil.rmtree(path)
        else:
            path.unlink()

    def is_workspace_product(filename):
        return any(filename == name or filename.startswith(name + '-') or
                   filename == 'lib' + name or filename.startswith('lib' + name + '-') or
                   filename.startswith('lib' + name + '.') or filename == name + '.d'
                   for name in names)

    release = target / 'release'
    for directory in [release, release / 'deps', release / 'examples']:
        if directory.exists():
            for artifact in directory.iterdir():
                if is_workspace_product(artifact.name):
                    discard(artifact)
    for directory in [release / '.fingerprint', release / 'build']:
        if directory.exists():
            for artifact in directory.iterdir():
                if any(artifact.name.startswith(name + '-') for name in package_names):
                    discard(artifact)
    for pattern in ['*.profraw', '*.profdata']:
        for profile in target.rglob(pattern):
            discard(profile)
    return {'workspace_targets': sorted(names), 'removed': sorted(removed),
            'scope': 'owned copied cache only; registry dependencies retained'}


def main():
    if os.environ.get('COVERAGE_VIA_LIGHTWEIGHT_MCP') != '1':
        raise SystemExit('Run this proof through lightweight-mcp')
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--fixture-id', required=True)
    args = parser.parse_args()
    if not re.fullmatch(r'[A-Za-z0-9_-]+', args.fixture_id):
        parser.error('invalid fixture identifier')
    root = Path.cwd()
    artifacts = root / 'target/coverage-2026-10-25'
    directory = artifacts / args.fixture_id
    directory.mkdir(exist_ok=False)
    source = directory / 'source'
    shutil.copytree(root, source, ignore=shutil.ignore_patterns('.git', 'target', '__pycache__'))
    fixture = source / 'crates/ai-history-core/src/scope_tests.rs'
    with fixture.open('a') as output:
        output.write('''
#[test]
fn coverage_foundation_expected_failure() {
    assert_eq!(1, 2, "intentional measurement failure fixture");
}
#[test]
fn coverage_foundation_sparse_success() {
    assert_eq!(2 + 2, 4);
}
''')
    target = directory / 'target'
    target.mkdir()
    subprocess.run(['cp', '--reflink=auto', '-a', str(artifacts / 'baseline-001') + '/.', str(target)], check=True)
    metadata_command = ['cargo', 'metadata', '--locked', '--no-deps', '--format-version', '1']
    metadata = json.loads(subprocess.check_output(metadata_command, text=True, env=native.base_environment()))
    cleanup = purge_workspace_artifacts(target, metadata)
    cleanup['metadata_command'] = metadata_command
    (directory / 'cache-reset.json').write_text(json.dumps(cleanup, indent=2) + '\n')
    env = native.measurement_environment(artifacts, directory, target)
    collection = ['cargo', 'llvm-cov', '--release', '--locked', '-p', 'ai-history-core',
                  '--lib', '--no-report', '--']
    os.chdir(source)
    try:
        failed = native.run_step(directory, 'failed-suite', collection + [
            'scope_tests::coverage_foundation_expected_failure', '--exact', '--test-threads=1'], env)
        failure_log = (directory / 'failed-suite.log').read_text()
        if failed == 0 or '1 failed' not in failure_log or 'intentional measurement failure fixture' not in failure_log:
            raise RuntimeError('expected a real Rust test assertion failure; inspect failed-suite.log')
        archived = 0
        for profile in target.rglob('*.profraw'):
            destination = directory / 'failed-profiles' / profile.relative_to(target)
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.move(profile, destination)
            archived += 1
        if not archived:
            raise RuntimeError('failed test did not retain raw profiles')
        sparse = native.run_step(directory, 'sparse-suite', collection + [
            'scope_tests::coverage_foundation_sparse_success', '--exact', '--test-threads=1'], env)
        if sparse or '1 passed' not in (directory / 'sparse-suite.log').read_text():
            raise RuntimeError('sparse fixture test did not pass')
        prefix = ['cargo', 'llvm-cov', 'report', '--release', '--locked', '-p', 'ai-history-core']
        for label, option, filename in [('json', '--json', 'coverage.json'), ('lcov', '--lcov', 'coverage.lcov')]:
            if native.run_step(directory, label, prefix + [option, '--output-path', str(directory / filename)], env):
                raise RuntimeError('fixture report export failed')
        low = native.run_step(directory, 'low-native-gate', prefix + ['--fail-under-lines', '91'], env)
        data = json.loads((directory / 'coverage.json').read_text())
        reported = [entry for datum in data['data'] for entry in datum['files']]
        if not reported or any(not Path(entry['filename']).is_relative_to(source) for entry in reported):
            raise RuntimeError('fixture report contains mappings outside its copied source root')
        lines = data['data'][0]['totals']['lines']
        if low == 0 or not lines['count'] or lines['covered'] * 100 >= 91 * lines['count']:
            raise RuntimeError('native low-coverage gate did not fail')
        result = {'status': 'pass: expected native failures proved', 'failed_suite_exit': failed,
                  'sparse_suite_exit': sparse, 'native_threshold_exit': low, 'native_lines': lines,
                  'failed_profiles_archived': archived,
                  'reported_file_count': len(reported), 'outside_fixture_source_count': 0,
                  'scope': 'generated copy of the existing workspace; no shipped Rust source changed'}
        (directory / 'proof.json').write_text(json.dumps(result, indent=2) + '\n')
        print(json.dumps(result, indent=2))
    finally:
        os.chdir(root)


if __name__ == '__main__':
    main()
