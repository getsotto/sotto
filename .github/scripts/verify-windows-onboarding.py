import os
import pathlib
import json
import shutil
import subprocess as sp
import tempfile
import winpty

project = pathlib.Path.cwd()
data = pathlib.Path(os.environ['SOTTO_DATA_DIR'])
password = 'disposable-fixture-password'
secret = 'synthetic-onboarding'

def cli(*args):
    return sp.check_output(['sotto', *args], text=True, timeout=30, stderr=sp.STDOUT)

def interactive(args, exchanges):
    # The pseudoterminal represents a developer terminal rather than a CI command.
    terminal_env = dict(os.environ)
    terminal_env.pop('CI', None)
    child = winpty.PtyProcess.spawn([shutil.which('sotto'), *args], env=terminal_env)
    try:
        for prompt, response in exchanges:
            received = ''
            while prompt not in received:
                try:
                    received += child.read()
                except EOFError:
                    details = repr(received[-2400:]) if args[0] == 'task' else '<omitted>'
                    raise RuntimeError(f'{args[0]} ended before the {prompt!r} prompt: {details}') from None
            child.write(response + '\r')
        try:
            while child.read():
                pass
        except EOFError:
            pass
        assert child.wait() == 0, f'{args[0]} returned a non-zero status'
    finally:
        if child.isalive():
            child.close(force=True)

def stored(target):
    listing = sp.check_output(['cmdkey', '/list'], text=True, errors='replace', timeout=10)
    return target + '.sotto' in listing

assert not stored('secret-key') and not stored('session')
assert pathlib.Path(os.environ['SOTTO_DATA_DIR']).resolve() == data.resolve()
interactive(['init', '--name', 'agent-onboarding', '--env', 'dev'], [
    ('Choose a master password:', password), ('Confirm master password:', password)])
assert stored('secret-key') and stored('session')
cli('unlock')
print('Windows Credential Manager contains the Sotto identity and session entries', flush=True)
interactive(['set', 'SOTTO_ONBOARDING_FIXTURE', '--env', 'dev'], [('Value:', secret)])
assert 'valid: 1 task' in cli('task', 'validate')
assert 'check-fixture' in cli('task', 'ls')
print('Initialised separately stored identity and declared synthetic task', flush=True)

mcp = sp.Popen(['sotto', 'mcp'], stdin=sp.PIPE, stdout=sp.PIPE, text=True)
number = 0

def send(method, params=None, notify=False):
    global number
    item = {'jsonrpc': '2.0', 'method': method}
    if params is not None:
        item['params'] = params
    if not notify:
        number += 1
        item['id'] = number
    mcp.stdin.write(json.dumps(item) + '\n')
    mcp.stdin.flush()
    if not notify:
        line = mcp.stdout.readline()
        assert secret not in line
        reply = json.loads(line)
        assert reply['id'] == number and 'error' not in reply, reply
        return reply['result']

def task(tool, args):
    return send('tools/call', {'name': tool, 'arguments': args})

def discover():
    assert task('list_tasks', {})['structuredContent']['tasks'][0]['name'] == 'check-fixture'

def run_task():
    return task('run_task', {'task': 'check-fixture', 'environment': 'dev'})

def denied(message):
    result = run_task()
    assert result['isError'] and message in result['structuredContent']['summary'], result

try:
    send('initialize', {'protocolVersion': '2025-11-25', 'capabilities': {},
        'clientInfo': {'name':'onboarding-smoke', 'version':'1'}})
    send('notifications/initialized', notify=True)
    discover()
    cli('lock')
    assert stored('secret-key') and not stored('session')
    discover()
    denied('no current local approval')
    print('MCP discovery worked while locked and refused the unapproved task', flush=True)

    interactive(['task', 'approve', 'check-fixture', '--env', 'dev'], [
        ('Approve this task and environment?', 'y')])
    denied('locked')
    interactive(['unlock'], [('Master password:', password)])
    assert stored('session')
    assert 'completed successfully' in cli('task', 'run', 'check-fixture', '--env', 'dev')
    result = run_task()
    assert not result['isError'] and result['structuredContent']['exit_code'] == 0, result
    print('Interactive approval and unlock enabled successful CLI and MCP runs', flush=True)

    cli('task', 'revoke', 'check-fixture', '--env', 'dev')
    discover()
    denied('no current local approval')
    cli('lock')
    print('Revocation preserved discovery and blocked future runs', flush=True)
finally:
    mcp.stdin.close()
    assert mcp.wait(timeout=10) == 0
