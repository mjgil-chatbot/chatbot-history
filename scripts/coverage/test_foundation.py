"""Regression proofs for native failure propagation and source mapping gates."""
import copy
import json
import hashlib
import os
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
from pathlib import Path

import gate

ROOT = Path(__file__).resolve().parents[2]
BASE = ROOT / 'target/coverage-2026-10-25'
FAKE_SERVER = r'''
import json,subprocess,sys
mode=sys.argv[1]
def send(value):
 print(json.dumps(value),flush=True)
for line in sys.stdin:
 request=json.loads(line)
 if request.get('method')=='initialize':
  send({'jsonrpc':'2.0','id':request['id'],'result':{'serverInfo':{'name':'other' if mode=='wrong-name' else 'lightweight-mcp','version':'fixture'},'capabilities':{},'protocolVersion':'2024-11-05'}})
 elif request.get('method')=='tools/call':
  send({'jsonrpc':'2.0','id':request['id'],'method':'ping'})
  reply=json.loads(sys.stdin.readline())
  if reply != {'jsonrpc':'2.0','id':request['id'],'result':{}}:
   raise RuntimeError('client confused server ping with tool response')
  if mode!='no-receipt':
   subprocess.run(request['params']['arguments']['command_override'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
  send({'jsonrpc':'2.0','id':request['id'],'result':{'content':[{'type':'text','text':'fixture result'}],'isError':False}})
'''


class MappingGateTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(dir=BASE)
        self.addCleanup(self.temporary.cleanup)
        self.source = Path(self.temporary.name)
        runtime = self.source / 'src/runtime.rs'
        runtime.parent.mkdir()
        runtime.write_text('pub fn enabled(value: u32) -> bool {\n    value > 0\n}\n')
        declarations = self.source / 'src/lib.rs'
        declarations.write_text('pub mod runtime;\n')
        self.discovered = ['src/lib.rs', 'src/runtime.rs']
        self.manifest = {'complete': True, 'files': [
            {'path': name, 'language': 'rust', 'classification': 'production',
             'sha256': hashlib.sha256((self.source / name).read_bytes()).hexdigest(),
             **({'executable_lines': 0, 'zero_line_reason': 'module declaration only'}
                if name.endswith('/lib.rs') else {'executable_lines': 2})}
            for name in self.discovered]}
        # Controlled report data tests gate semantics; real native proofs run separately.
        self.report = {'data': [{'files': [{'filename': str(runtime), 'summary': {
            metric: {'count': 2, 'covered': 1} for metric in ['lines', 'functions', 'regions']}}]}]}

    def evaluate(self, manifest=None, report=None, suite_exit=0, threshold=0):
        with patch.object(gate.subprocess, 'check_output', return_value='\0'.join(self.discovered)):
            return gate.evaluate(self.source, manifest or self.manifest,
                                 report or self.report, suite_exit, threshold)

    def test_complete_source_mapping_is_accepted_without_threshold(self):
        result = self.evaluate()
        self.assertEqual(result['errors'], [])
        self.assertEqual(result['production_totals']['lines']['count'], 2)

    def test_low_production_coverage_fails_91_gate(self):
        result = self.evaluate(threshold=91)
        self.assertTrue(any('below 91' in error for error in result['errors']))

    def test_failed_suite_cannot_pass_even_without_threshold(self):
        self.assertIn('test suite failed: exit 101', self.evaluate(suite_exit=101)['errors'])

    def test_missing_runtime_mapping_fails(self):
        report = copy.deepcopy(self.report)
        for data in report['data']:
            data['files'] = [entry for entry in data['files']
                             if not entry['filename'].endswith('/runtime.rs')]
        result = self.evaluate(report=report)
        self.assertIn('unmapped production source: src/runtime.rs', result['errors'])

    def test_runtime_cannot_receive_declaration_waiver(self):
        report = copy.deepcopy(self.report)
        manifest = copy.deepcopy(self.manifest)
        for data in report['data']:
            data['files'] = [entry for entry in data['files']
                             if not entry['filename'].endswith('/runtime.rs')]
        for entry in manifest['files']:
            if entry['path'].endswith('/runtime.rs'):
                entry.update(executable_lines=0, zero_line_reason='incorrect declaration claim')
        result = self.evaluate(manifest=manifest, report=report)
        self.assertTrue(any('unmapped production source' in error for error in result['errors']))

    def test_missing_inventory_entry_fails(self):
        manifest = copy.deepcopy(self.manifest)
        manifest['files'] = [entry for entry in manifest['files']
                             if not entry['path'].endswith('/runtime.rs')]
        self.assertIn('source missing from inventory: src/runtime.rs',
                      self.evaluate(manifest=manifest)['errors'])

    def test_stale_source_hash_fails(self):
        manifest = copy.deepcopy(self.manifest)
        manifest['files'][0]['sha256'] = '0' * 64
        self.assertTrue(any('stale source hash' in error
                            for error in self.evaluate(manifest=manifest)['errors']))

    def test_invalid_native_counts_fail(self):
        report = copy.deepcopy(self.report)
        entry = next(entry for entry in report['data'][0]['files']
                     if entry['filename'].endswith('/runtime.rs'))
        entry['summary']['lines']['covered'] = entry['summary']['lines']['count'] + 1
        self.assertTrue(any('invalid native lines counts' in error
                            for error in self.evaluate(report=report)['errors']))

    def test_missing_report_file_fails_cli(self):
        result = subprocess.run([sys.executable, str(ROOT / 'scripts/coverage/gate.py'),
                                 '--manifest', str(ROOT / 'docs/coverage-source-inventory-2026-10-25.json'),
                                 '--report', str(BASE / 'does-not-exist.json'), '--suite-exit', '0'],
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 2)
        self.assertIn('No such file', result.stdout)


class McpClientTests(unittest.TestCase):
    def invoke(self, mode, exit_code=0):
        with tempfile.TemporaryDirectory(dir=BASE) as temporary:
            temporary = Path(temporary)
            server = temporary / 'fake_server.py'
            server.write_text(FAKE_SERVER)
            config = temporary / 'mcp.json'
            config.write_text(json.dumps({'mcpServers': {'lightweight-tests': {
                'command': sys.executable, 'args': [str(server), mode]}}}))
            command = [sys.executable, str(ROOT / 'scripts/coverage/mcp.py'),
                       '--config', str(config), '--project', str(ROOT), '--evidence',
                       str(temporary / 'evidence'), '--name', 'protocol-proof', '--timeout', '20',
                       '--', sys.executable, '-c', f'print("captured fixture output");raise SystemExit({exit_code})']
            result = subprocess.run(command, capture_output=True, text=True)
            receipt = temporary / 'evidence/protocol-proof.command.json'
            return result, json.loads(receipt.read_text()) if receipt.is_file() else None

    def test_ping_id_collision_and_native_success(self):
        result, receipt = self.invoke('normal')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(receipt['exit_code'], 0)

    def test_native_failure_is_not_hidden_by_successful_tool_response(self):
        result, receipt = self.invoke('normal', exit_code=7)
        self.assertEqual(result.returncode, 7, result.stderr)
        self.assertEqual(receipt['exit_code'], 7)

    def test_no_receipt_cannot_claim_success(self):
        result, receipt = self.invoke('no-receipt')
        self.assertEqual(result.returncode, 2)
        self.assertIsNone(receipt)
        self.assertIn('No native command exit receipt', result.stderr)

    def test_wrong_server_identity_is_rejected(self):
        result, receipt = self.invoke('wrong-name')
        self.assertEqual(result.returncode, 2)
        self.assertIsNone(receipt)
        self.assertIn('did not identify as lightweight-mcp', result.stderr)


class CargoAdapterTests(unittest.TestCase):
    def invoke(self, arguments):
        with tempfile.TemporaryDirectory(dir=BASE) as temporary:
            directory = Path(temporary)
            fake_cargo = directory / 'fake-cargo'
            record = directory / 'invocation.json'
            fake_cargo.write_text(
                '#!/usr/bin/env python3\nimport json,os,sys\n'
                'from pathlib import Path\n'
                'Path(os.environ["ADAPTER_FIXTURE_RECORD"]).write_text(json.dumps(sys.argv[1:]))\n')
            fake_cargo.chmod(0o755)
            log = directory / 'adapter.jsonl'
            env = dict(os.environ, COVERAGE_REAL_CARGO=str(fake_cargo),
                       COVERAGE_CARGO_LOG=str(log), ADAPTER_FIXTURE_RECORD=str(record))
            result = subprocess.run([sys.executable, str(ROOT / 'scripts/coverage/cargo_adapter.py'),
                                     *arguments], env=env, capture_output=True, text=True)
            return (result, json.loads(record.read_text()) if record.exists() else None,
                    json.loads(log.read_text()) if log.exists() else None)

    def test_explicit_locked_release_command_is_recorded_without_mutation(self):
        arguments = ['test', '--release', '--locked', '--workspace', '--', '--test-threads=1']
        result, invoked, receipt = self.invoke(arguments)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(invoked, arguments)
        self.assertEqual(receipt['original'], arguments)
        self.assertEqual(receipt['executed'][1:], arguments)

    def test_missing_flags_and_profile_overrides_cannot_start_compilation(self):
        for arguments in [['check', '--locked'], ['doc', '--release'],
                          ['test', '--release', '--locked', '--debug'],
                          ['build', '--release', '--locked', '--profile=dev'],
                          ['rustc', '--release', '--locked', '--profile', 'dev']]:
            with self.subTest(arguments=arguments):
                result, invoked, receipt = self.invoke(arguments)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn('coverage adapter', result.stderr)
                self.assertIsNone(invoked)
                self.assertIsNone(receipt)


if __name__ == '__main__':
    unittest.main()
