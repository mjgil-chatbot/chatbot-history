#!/usr/bin/env python3
"""Validate native Rust production coverage without silently losing source files."""
import argparse
import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path


def evaluate(root, manifest, report, suite_exit, threshold):
    errors = []
    if suite_exit != 0:
        errors.append(f'test suite failed: exit {suite_exit}')
    if not manifest.get('complete'):
        errors.append('production inventory is incomplete')
    listed = {entry['path']: entry for entry in manifest['files']}
    if len(listed) != len(manifest['files']):
        errors.append('duplicate source inventory entries')
    source = subprocess.check_output(
        ['git', '-C', str(root), 'ls-files', '--cached', '--others', '--exclude-standard', '-z'],
        text=True).split('\0')
    discovered = {p for p in source if p.endswith(('.rs', '.py', '.sh')) or p == '.githooks/pre-commit'}
    for name in sorted(discovered - listed.keys()):
        errors.append(f'source missing from inventory: {name}')
    for name in sorted(listed.keys() - discovered):
        errors.append(f'inventory file absent from source: {name}')
    mapped = {}
    for datum in report['data']:
        for entry in datum['files']:
            path = Path(entry['filename'])
            if not path.is_absolute():
                path = root / path
            if path.is_relative_to(root):
                name = str(path.relative_to(root))
                if name in mapped:
                    errors.append(f'duplicate native source mapping: {name}')
                mapped[name] = entry['summary']
    totals = {metric: {'covered': 0, 'count': 0} for metric in ['lines', 'functions', 'regions']}
    for name, entry in listed.items():
        path = root / name
        if path.is_absolute() and not path.resolve().is_relative_to(root):
            errors.append(f'inventory path escapes repository: {name}')
            continue
        if not path.is_file():
            errors.append(f'source file missing: {name}')
            continue
        if hashlib.sha256(path.read_bytes()).hexdigest() != entry['sha256']:
            errors.append(f'stale source hash: {name}')
        if entry['classification'] == 'verification':
            if not entry.get('classification_reason'):
                errors.append(f'unexplained verification classification: {name}')
            continue
        if entry['classification'] != 'production' or entry['language'] != 'rust':
            errors.append(f'unsupported production classification/language: {name}')
            continue
        if name not in mapped:
            code = '\n'.join(line for line in path.read_text().splitlines()
                             if not line.lstrip().startswith('//'))
            forbidden = re.search(r'\b(fn|impl|static|const|macro_rules|derive)\b', code)
            if entry.get('executable_lines') != 0 or not entry.get('zero_line_reason') or forbidden:
                errors.append(f'unmapped production source: {name}')
            continue
        for metric, values in totals.items():
            native = mapped[name][metric]
            if not 0 <= native['covered'] <= native['count']:
                errors.append(f'invalid native {metric} counts: {name}')
                continue
            for field in ['covered', 'count']:
                values[field] += native[field]
    for metric, values in totals.items():
        values['percent'] = 100 * values['covered'] / values['count'] if values['count'] else None
    lines = totals['lines']
    if not lines['count']:
        errors.append('production report contains no executable lines')
    elif lines['covered'] * 100 < threshold * lines['count']:
        errors.append(f'production line coverage {lines["percent"]:.6f}% is below {threshold}%')
    return {'status': 'fail' if errors else 'pass', 'errors': errors,
            'production_totals': totals, 'suite_exit_code': suite_exit, 'threshold': threshold}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, default=Path.cwd())
    parser.add_argument('--manifest', type=Path, required=True)
    parser.add_argument('--report', type=Path, required=True)
    parser.add_argument('--suite-exit', type=int, required=True)
    parser.add_argument('--threshold', type=float, default=91)
    parser.add_argument('--output', type=Path)
    args = parser.parse_args()
    result = evaluate(args.root.resolve(), json.loads(args.manifest.read_text()),
                      json.loads(args.report.read_text()), args.suite_exit, args.threshold)
    text = json.dumps(result, indent=2) + '\n'
    if args.output:
        args.output.write_text(text)
    print(text, end='')
    return 0 if result['status'] == 'pass' else 1


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, KeyError, ValueError, TypeError, subprocess.CalledProcessError) as error:
        print(json.dumps({'status': 'fail', 'errors': [str(error)]}))
        sys.exit(2)
