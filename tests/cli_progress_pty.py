#!/usr/bin/env python3
"""Exercise the real build CLI's transient line in a native PTY (no 1C license).

Build eska, eska-build and tests/fixtures/ibcmd first. ESKA_TEST_ROOT must point to
our sibling playground; only this script's unique directory is removed.
"""
import argparse
import errno
import fcntl
import json
import os
from pathlib import Path
import pty
import re
import select
import struct
import subprocess
import sys
import tempfile
import termios
import time

FRAMES = set('⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏')
ANSI = re.compile(r'\x1b\[([?0-9;]*)([A-Za-z])')


def screen(text, width):
    rows, column = [''], 0
    index = 0
    for match in ANSI.finditer(text):
        for char in text[index:match.start()]:
            if char == '\r':
                column = 0
            elif char == '\n':
                rows.append('')
                column = 0
            else:
                if column >= width:
                    rows.append('')
                    column = 0
                rows[-1] = rows[-1].ljust(column)[:column] + char + rows[-1][column + 1:]
                column += 1
        code, command = match.groups()
        if command == 'G':
            column = int(code or '1') - 1
        elif command == 'K' and code == '2':
            rows[-1] = ''
        elif command in ['h', 'l'] and code == '?2004':
            pass
        else:
            raise AssertionError(f'unexpected terminal sequence {match.group()}')
        index = match.end()
    # The final command result contains no cursor instructions.
    for char in text[index:]:
        if char == '\r':
            column = 0
        elif char == '\n':
            rows.append('')
            column = 0
        else:
            if column >= width:
                rows.append('')
                column = 0
            rows[-1] = rows[-1].ljust(column)[:column] + char + rows[-1][column + 1:]
            column += 1
    return rows


def run(args, env, directory, width, answer=None):
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack('HHHH', 30, width, 0, 0))
    def controlling_terminal():
        os.setsid()
        fcntl.ioctl(0, termios.TIOCSCTTY, 0)
    process = subprocess.Popen(args, cwd=directory, env=env, stdin=slave, stdout=slave, stderr=slave, preexec_fn=controlling_terminal)
    os.close(slave)
    data = bytearray()
    while True:
        if select.select([master], [], [], 20)[0]:
            try:
                chunk = os.read(master, 65536)
            except OSError as error:
                if error.errno != errno.EIO:
                    raise
                break
            if not chunk:
                break
            data.extend(chunk)
            if answer and answer[0].encode() in data:
                assert not any(FRAMES.intersection(row) for row in screen(data.decode('utf-8'), width))
                time.sleep(0.2)
                os.write(master, answer[1])
                answer = None
        else:
            process.kill()
            raise AssertionError(f'CLI stalled: {data.decode("utf-8", errors="replace")}')
    os.close(master)
    return process.wait(timeout=10), data.decode('utf-8')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--ibcmd', type=Path, required=True)
    options = parser.parse_args()
    binary, native = options.binary.resolve(), options.ibcmd.resolve()
    repository = Path(__file__).resolve().parents[1]
    root = Path(os.environ['ESKA_TEST_ROOT']).resolve()
    assert root == (repository / '../eska-playground').resolve()
    with tempfile.TemporaryDirectory(prefix='cli-progress-pty-', dir=root) as directory:
        lab = Path(directory)
        wrapper = lab / 'ibcmd'
        wrapper.write_text(f'''#!{sys.executable}
import os, subprocess, sys, time
if sys.argv[1:] != ['--version']:
    print('[INFO] PTY-first-diagnostic', flush=True)
    time.sleep(0.36)
    print('[WARN] PTY-second-diagnostic', flush=True)
    time.sleep(0.36)
if sys.argv[1:4] == ['infobase', 'config', 'export'] and 'PTY_EXPORT_DELAY' in os.environ:
    print('[INFO] repeat-export-info', flush=True)
    time.sleep(float(os.environ['PTY_EXPORT_DELAY']))
    print('[INFO] repeat-export-info', flush=True)
sys.exit(subprocess.call([{str(native)!r}, *sys.argv[1:]]))
''')
        wrapper.chmod(0o700)
        artifact = lab / 'source.cf'
        artifact.write_text('<MetaDataObject xmlns="http://v8.1c.ru/8.3/MDClasses"><Configuration uuid="11111111-1111-1111-1111-111111111111"><Properties><Name>Demo</Name></Properties></Configuration></MetaDataObject>')
        env = dict(os.environ, NO_COLOR='1', ESKA_CONFIG_DIR=str(lab / 'config'), FAKE_IBCMD_STANDALONE_FILES='1')
        env.pop('ESKA_OPERATION_PROGRESS', None)
        for locale in ['ru', 'en']:
            for width in [24, 48, 120]:
                for fail in [False, True]:
                    env['FAKE_IBCMD_FAIL_EXPORT'] = '1' if fail else '0'
                    args = [str(binary), '--lang', locale, 'unpack', str(artifact), str(lab / f'{locale}-{width}-{fail}'), '--platform-version', '8.3.27.2325', '--ibcmd', str(wrapper)]
                    code, text = run(args, env, lab, width)
                    assert (code != 0) == fail, (code, text)
                    assert len(FRAMES.intersection(text)) >= 3, text
                    assert 'PTY-first-diagnostic' in text and 'PTY-second-diagnostic' in text
                    assert not any(FRAMES.intersection(row) for row in screen(text, width)), text
                    for drawn in re.findall(r'\x1b\[2K([^\x1b\r\n]*)', text):
                        if drawn[:1] in FRAMES:
                            assert len(drawn) < width, (width, drawn)
                    print(f'PASS unpack {locale} width={width} error={fail}: animation, diagnostics, cleanup')
            env['FAKE_IBCMD_FAIL_EXPORT'] = '0'
            args = [str(binary), '--lang', locale, 'unpack', str(artifact), str(lab / f'{locale}-json'), '--format', 'json', '--platform-version', '8.3.27.2325', '--ibcmd', str(wrapper)]
            code, text = run(args, env, lab, 80)
            assert code == 0 and '\x1b' not in text and not FRAMES.intersection(text), text
            print(f'PASS JSON {locale}: no animation or terminal escapes')
            project = lab / f'project-{locale}'
            (project / 'src').mkdir(parents=True)
            (project / 'src/Configuration.xml').write_bytes(artifact.read_bytes())
            (project / 'eska.toml').write_text('[project]\ntype="configuration"\n')
            args = [str(binary), '--lang', locale, '--project-dir', str(project), 'build', '--platform-version', '8.3.27.2325', '--ibcmd', str(wrapper)]
            code, text = run(args, env, lab, 48)
            assert code == 0 and len(FRAMES.intersection(text)) >= 3, (code, text)
            assert not any(FRAMES.intersection(row) for row in screen(text, 48)), text
            print(f'PASS build {locale}: stage changes, animation, cleanup')
            vcs = lab / f'vcs-{locale}'
            counter = lab / f'vcs-count-{locale}'
            vcs.write_text(f'''#!{sys.executable}
import json, os, pathlib, time
counter=pathlib.Path({str(counter)!r})
count=int(counter.read_text())+1 if counter.exists() else 1
counter.write_text(str(count))
if count > 1: time.sleep(float(os.environ.get('PTY_SOURCE_DELAY', '0.7')))
print(json.dumps({{"schema_version":1,"operation":"source_changes","data":{{"local_changes":1}},"error":None}}))
''')
            vcs.chmod(0o700)
            (project / 'eska.toml').write_text(f"[project]\nname='{project.name}'\ntype='configuration'\n")
            (lab / 'eska.toml').write_text(f"[workspace.members.demo]\nconfiguration='{project.name}'\n")
            args = [str(binary.with_name('eska')), '--lang', locale, 'import', '-p', project.name,
                    str(artifact), '--platform-version', '8.3.27.2325', '--ibcmd', str(wrapper)]
            import_env = dict(env, ESKA_VCS_BINARY=str(vcs), PTY_EXPORT_DELAY='16.2' if locale == 'en' else '1.2')
            prompt = 'Перезаписать текущие исходники?' if locale == 'ru' else 'Overwrite the current sources?'
            code, text = run(args, import_env, lab, 160, answer=(prompt, b'y'))
            assert code == 0, (code, text)
            rows = [row.rstrip() for row in screen(text, 160)]
            phases = (['Создание информационной базы', 'Загрузка конфигурации', 'Экспорт конфигурации в XML', 'Импорт исходников']
                      if locale == 'ru' else ['Creating the infobase', 'Loading the configuration', 'Exporting configuration to XML', 'Importing source files'])
            stage_time = 'на этапе' if locale == 'ru' else 'in this stage'
            summaries = []
            for label in phases:
                matches = [row for row in rows if row.startswith(f'[INFO] {label} · {stage_time} ')]
                assert len(matches) == 1, (label, rows)
                summaries.append(matches[0])
            assert [rows.index(row) for row in summaries] == sorted(rows.index(row) for row in summaries)
            print(*summaries, sep="\n")
            assert rows.count('[INFO] repeat-export-info') == 2, rows
            assert rows.count('[WARN] PTY-second-diagnostic') == 3, rows
            assert len(FRAMES.intersection(text.split(prompt)[-1])) >= 3, text
            assert not any(FRAMES.intersection(row) for row in rows), rows
            if locale == 'en':
                assert re.search(r'in this stage 0:00:(1[6-9]|[2-5]\d)', summaries[2]), summaries
                assert 'platform messages' in summaries[2] and 'platform messages' not in summaries[3]
                assert 'Exporting configuration to XML · in this stage 0:00:15' in text
                counter.write_text('0')
                piped = subprocess.run([*args, '--force'], env=dict(env, ESKA_VCS_BINARY=str(vcs), PTY_SOURCE_DELAY='15.5'),
                                       cwd=lab, capture_output=True, check=True)
                log = piped.stderr.decode()
                assert '\x1b' not in log and not FRAMES.intersection(log)
                local = log[log.index('[INFO] Importing source files'):]
                assert 'in this stage 0:00:15' in local and 'platform' not in local, local
                assert all(label in log for label in phases)
                machine = subprocess.run([*args, '--dry-run', '--format', 'json'], cwd=lab,
                                         env=dict(env, ESKA_VCS_BINARY=str(vcs), ESKA_OPERATION_PROGRESS='1'),
                                         capture_output=True, check=True)
                assert json.loads(machine.stdout)['applied'] is False and b'\x1b' not in machine.stderr
                records = [json.loads(row) for row in machine.stderr.splitlines() if row.startswith(b'{')]
                assert records and all(row['phase'] == 'unpack' for row in records)
            sentinel = project / 'src/keep-on-failure.txt'
            sentinel.write_text('original')
            if locale == 'en':
                code, failed = run([*args, '--force'], dict(env, ESKA_VCS_BINARY=str(vcs),
                                       FAKE_IBCMD_FAIL_LOAD='1'), lab, 160)
                failed_rows = screen(failed, 160)
                assert code != 0 and '[ERROR] fake load failure' in failed
                assert any(row.startswith('[INFO] Loading the configuration · in this stage') for row in failed_rows)
                assert not any(FRAMES.intersection(row) for row in failed_rows)
                assert phases[2] not in failed and sentinel.read_text() == 'original'
            code, refused = run(args, dict(env, ESKA_VCS_BINARY=str(vcs)), lab, 160, answer=(prompt, b'\x1b'))
            assert code != 0 and prompt in refused and phases[-1] not in refused
            assert not any(FRAMES.intersection(row) for row in screen(refused, 160))
            assert sentinel.read_text() == 'original'
            (lab / 'eska.toml').unlink()
            print(f'PASS eska import {locale}: final stage times, retained diagnostics, confirmation and refusal')
            apply_project = lab / f'apply-{locale}'
            for folder in ['src', '.eska', 'test-base']:
                (apply_project / folder).mkdir(parents=True)
            (apply_project / 'test-base/1Cv8.1CD').write_text('')
            (apply_project / 'eska.toml').write_text('[project]\ntype="configuration"\n')
            (apply_project / 'src/Configuration.xml').write_bytes(artifact.read_bytes())
            platform = apply_project / 'ibcmd'
            platform.write_text(f'''#!{sys.executable}
import sys, time
args=sys.argv[1:]
if args == ['--version']: print('8.3.27.2342')
elif args[:3] == ['infobase','config','generation-id']: print('a'*40)
elif args[:3] == ['infobase','config','checksum']: sys.exit(2)
elif args[:3] == ['infobase','config','import']: sys.stdin.read()
elif args[:3] == ['infobase','config','apply']:
    print('[INFO] Reading configuration', flush=True)
    time.sleep(0.4)
    print('[INFO] Updating database', flush=True)
    time.sleep(0.4)
else: sys.exit(2)
''')
            platform.chmod(0o700)
            settings = "[test.infobase]\nkind='file'\npath='test-base'\n[test.runner]\nkind='local'\nversion='8.3.27.2342'\nibcmd=" + json.dumps(str(platform)) + '\n'
            (apply_project / '.eska/settings_local.toml').write_text(settings)
            args = [str(binary), '--lang', locale, '--project-dir', str(apply_project), 'apply', '--initialize']
            preview = subprocess.run([*args, '--format', 'json'], env=env, cwd=apply_project, capture_output=True, check=True)
            token = json.loads(preview.stdout)['plan']['confirmation']
            code, text = run([*args, '--confirm', token], env, apply_project, 48)
            assert code == 0 and len(FRAMES.intersection(text)) >= 3, (code, text)
            assert not any(FRAMES.intersection(row) for row in screen(text, 48)), text
            print(f'PASS apply {locale}: phase changes, quiet wait, cleanup')
            args = [str(binary), '--lang', locale, 'unpack', str(artifact), str(lab / f'{locale}-pipe'), '--platform-version', '8.3.27.2325', '--ibcmd', str(wrapper)]
            piped = subprocess.run(args, env=env, cwd=lab, capture_output=True, check=True)
            text = piped.stdout.decode() + piped.stderr.decode()
            assert '\x1b' not in text and not FRAMES.intersection(text), text
            print(f'PASS non-TTY {locale}: no animation or escapes')
            for setting in ['0', '1']:
                args = [str(binary), '--lang', locale, 'unpack', str(artifact), str(lab / f'{locale}-setting-{setting}'), '--platform-version', '8.3.27.2325', '--ibcmd', str(wrapper)]
                code, text = run(args, dict(env, ESKA_OPERATION_PROGRESS=setting), lab, 48)
                assert code == 0 and '\x1b' not in text and not FRAMES.intersection(text), text
                if setting == '1':
                    records = [json.loads(line) for line in text.splitlines() if line.startswith('{')]
                    assert any(row.get('kind') == 'operation_progress' for row in records), text
                print(f'PASS ESKA_OPERATION_PROGRESS={setting} {locale}: no terminal animation')




if __name__ == '__main__':
    main()
