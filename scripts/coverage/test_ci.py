"""CI orchestration failure proofs; real build acceptance uses the isolated MCP run."""
import copy
import json
import tempfile
import unittest
from pathlib import Path

import ci
import build_contracts
from prove_native_failures import purge_workspace_artifacts


class PipelineTests(unittest.TestCase):
    def test_native_failure_stops_following_steps_and_retains_exact_exit(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            invoked = []
            def runner(_directory, label, command, _env):
                invoked.append((label, command))
                return 101
            result = ci.run_pipeline(directory, [('suite', ['controlled-suite']),
                                                ('publish', ['must-not-run'])], {}, runner)
            self.assertEqual(result, 101)
            self.assertEqual(invoked, [('suite', ['controlled-suite'])])
            receipt = json.loads((directory / 'summary.json').read_text())
            self.assertEqual(receipt['status'], 'fail')
            self.assertEqual(receipt['checks'][0]['exit_code'], 101)

    def test_runner_exception_still_retains_failed_summary(self):
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            def runner(*_args):
                raise OSError('controlled unavailable executable')
            with self.assertRaisesRegex(OSError, 'controlled unavailable'):
                ci.run_pipeline(directory, [('suite', ['fixture'])], {}, runner)
            receipt = json.loads((directory / 'summary.json').read_text())
            self.assertEqual(receipt['status'], 'fail')
            self.assertIn('controlled unavailable', receipt['error'])

    def test_success_requires_every_operation_and_failure_proof_is_explicit(self):
        plan = ci.command_plan('owned-fixture', True)
        self.assertEqual([name for name, _ in plan][-3:], ['native', 'reports', 'native-failure-proof'])
        self.assertEqual(ci.command_plan('owned-fixture', False), plan[:-1])
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            self.assertEqual(ci.run_pipeline(directory, plan, {}, lambda *_args: 0), 0)
            receipt = json.loads((directory / 'summary.json').read_text())
            self.assertEqual(receipt['status'], 'pass')
            self.assertEqual(len(receipt['checks']), len(plan))


class ConsumerProofTests(unittest.TestCase):
    def metadata(self):
        edge = lambda name, kind: {'name': name, 'kind': kind, 'target': None, 'optional': False}
        packages = [
            {'id': 'cli', 'name': 'ai-history-cli', 'features': {},
             'targets': [{'name': 'ai-history', 'kind': ['bin']}],
             'dependencies': [edge('ai-history-snapshot', None)]},
            {'id': 'snapshot', 'name': 'ai-history-snapshot', 'features': {}, 'targets': [],
             'dependencies': [edge('ai-history-testkit', 'dev')]},
            {'id': 'testkit', 'name': 'ai-history-testkit', 'features': {}, 'targets': [], 'dependencies': []},
        ]
        return {'packages': packages, 'workspace_members': ['cli', 'snapshot', 'testkit']}

    def test_optional_platform_runtime_edge_prevents_helper_exclusion(self):
        metadata = self.metadata()
        proof = build_contracts.consumer_proof(metadata)
        self.assertTrue(proof['testkit_is_verification_only'])
        self.assertEqual(proof['runtime_closure'], ['ai-history-cli', 'ai-history-snapshot'])
        for kind in [None, 'normal']:
            changed = copy.deepcopy(metadata)
            edge = changed['packages'][1]['dependencies'][0]
            edge.update(kind=kind, optional=True, target='cfg(windows)')
            with self.assertRaisesRegex(RuntimeError, 'runtime consumer'):
                build_contracts.consumer_proof(changed)

    def test_new_workspace_feature_requires_explicit_measurement_matrix(self):
        metadata = self.metadata()
        metadata['packages'][0]['features'] = {'new-feature': []}
        with self.assertRaisesRegex(RuntimeError, 'extend the measured matrix'):
            build_contracts.consumer_proof(metadata)


class FixtureCacheTests(unittest.TestCase):
    def test_all_workspace_binaries_and_integrations_are_removed_but_registry_cache_survives(self):
        with tempfile.TemporaryDirectory() as temporary:
            target = Path(temporary)
            workspace = ['release/ai-history', 'release/ai-history.d',
                         'release/libai_history_core.rlib',
                         'release/deps/process-fixture', 'release/deps/libai_history_core-fixture.rlib',
                         'release/examples/demo-fixture',
                         'release/.fingerprint/ai-history-core-fixture/stamp',
                         'release/build/ai-history-core-fixture/output',
                         'old.profdata', 'release/old.profraw']
            registry = ['release/deps/libserde-fixture.rlib',
                        'release/.fingerprint/serde-fixture/stamp',
                        'release/build/libsqlite3-sys-fixture/output']
            for name in workspace + registry:
                path = target / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text('owned cache fixture')
            metadata = {'workspace_members': ['core', 'cli'], 'packages': [
                {'id': 'core', 'name': 'ai-history-core', 'targets': [{'name': 'ai_history_core'}]},
                {'id': 'cli', 'name': 'ai-history-cli', 'targets': [{'name': 'ai-history'}, {'name': 'process'}, {'name': 'demo'}]},
            ]}
            receipt = purge_workspace_artifacts(target, metadata)
            self.assertIn('release/ai-history', receipt['removed'])
            for name in workspace:
                self.assertFalse((target / name).exists(), name)
            for name in registry:
                self.assertEqual((target / name).read_text(), 'owned cache fixture')


if __name__ == '__main__':
    unittest.main()
