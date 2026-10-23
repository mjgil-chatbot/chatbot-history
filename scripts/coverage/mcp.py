#!/usr/bin/env python3
"""Run one command through lightweight-mcp and preserve native exit status."""
import argparse
import json
import os
import re
import select
import subprocess
import sys
import time
from pathlib import Path


class StdioClient:
    def __init__(self, process):
        self.process = process
        self.buffer = b''

    def send(self, message):
        self.process.stdin.write(json.dumps(message).encode() + b'\n')
        self.process.stdin.flush()

    def request(self, identifier, method, params, timeout):
        self.send({'jsonrpc': '2.0', 'id': identifier, 'method': method, 'params': params})
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if b'\n' not in self.buffer:
                remaining = max(0, deadline - time.monotonic())
                if not select.select([self.process.stdout], [], [], min(20, remaining))[0]:
                    continue
                chunk = os.read(self.process.stdout.fileno(), 65536)
                if not chunk:
                    raise RuntimeError('MCP server closed stdout; inspect the server log before retrying')
                self.buffer += chunk
            while b'\n' in self.buffer:
                line, self.buffer = self.buffer.split(b'\n', 1)
                message = json.loads(line)
                if message.get('method') == 'ping' and 'id' in message:
                    self.send({'jsonrpc': '2.0', 'id': message['id'], 'result': {}})
                elif 'method' not in message and message.get('id') == identifier:
                    if 'error' in message:
                        raise RuntimeError(json.dumps(message['error']))
                    return message
        raise TimeoutError('MCP request timed out; inspect this operation before retrying')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    configured = os.environ.get('LIGHTWEIGHT_MCP_CONFIG')
    parser.add_argument('--config', type=Path,
                        default=Path(configured) if configured else None, required=not configured)
    parser.add_argument('--server', default='lightweight-tests')
    parser.add_argument('--project', type=Path, default=Path.cwd())
    parser.add_argument('--evidence', type=Path)
    parser.add_argument('--name', required=True)
    parser.add_argument('--timeout', type=int, default=3600)
    parser.add_argument('command', nargs=argparse.REMAINDER)
    args = parser.parse_args()
    if not re.fullmatch(r'[A-Za-z0-9_-]+', args.name):
        parser.error('--name must contain only letters, numbers, underscores or hyphens')
    command = args.command[1:] if args.command[:1] == ['--'] else args.command
    if not command:
        parser.error('provide a command after --')
    root = args.project.resolve()
    evidence = args.evidence or root / 'target/coverage-2026-10-25/evidence'
    evidence = evidence.resolve()
    evidence.mkdir(parents=True, exist_ok=True)
    base = evidence / args.name
    if any(evidence.glob(args.name + '.*')):
        parser.error('evidence name already exists; inspect the operation and choose a new name')
    config = json.loads(args.config.read_text())['mcpServers'][args.server]
    env = os.environ.copy()
    env.update(config.get('env', {}))
    env.update({'GOMAXPROCS': '2', 'TOKIO_WORKER_THREADS': '2'})
    capture = Path(__file__).resolve().with_name('capture.py')
    params = {'name': 'run_test', 'arguments': {
        'project_path': str(root), 'system': 'custom', 'timeout_seconds': args.timeout,
        'command_override': ['env', 'COVERAGE_VIA_LIGHTWEIGHT_MCP=1', 'python3',
                             str(capture), str(base), *command]}}
    base.with_suffix('.request.json').write_text(json.dumps(params, indent=2) + '\n')
    with base.with_suffix('.server.log').open('w') as server_log:
        process = subprocess.Popen([config['command'], *config.get('args', [])],
                                   stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                   stderr=server_log, env=env)
        try:
            client = StdioClient(process)
            initialized = client.request(1, 'initialize', {
                'protocolVersion': '2024-11-05', 'capabilities': {},
                'clientInfo': {'name': 'chatbot-history-coverage', 'version': '1'}}, 30)
            base.with_suffix('.initialize.json').write_text(json.dumps(initialized, indent=2) + '\n')
            if initialized['result']['serverInfo']['name'] != 'lightweight-mcp':
                raise RuntimeError('Configured server did not identify as lightweight-mcp')
            client.send({'jsonrpc': '2.0', 'method': 'notifications/initialized'})
            response = client.request(2, 'tools/call', params, args.timeout + 60)
            base.with_suffix('.response.json').write_text(json.dumps(response, indent=2) + '\n')
            for content in response.get('result', {}).get('content', []):
                if content.get('type') == 'text':
                    print(content['text'])
            if response.get('result', {}).get('isError'):
                return 2
            receipt_path = base.with_suffix('.command.json')
            if not receipt_path.is_file():
                raise RuntimeError('No native command exit receipt; inspect the operation before retrying')
            code = json.loads(receipt_path.read_text())['exit_code']
            return code if code >= 0 else 128 - code
        finally:
            process.terminate()
            try:
                process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, KeyError, ValueError, RuntimeError, TimeoutError) as error:
        print(str(error), file=sys.stderr)
        sys.exit(2)
