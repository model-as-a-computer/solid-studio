#!/usr/bin/env python3
"""Replay selected actions on disposable copies of the installed macOS release, via Relax JIT."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
import time

HERE = Path(__file__).resolve().parent
REVIEW = HERE.parent
ROOT = REVIEW.parents[2]
HOME = Path.home()


def clone(src, dst):
    if any(f.is_symlink() for f in src.rglob('*')):
        raise ValueError(f"expected plain files only in {src}")
    shutil.copytree(src, dst)


def wrap(app, name, wrapper):
    path = app/'bin'/name
    path.rename(path.with_name(name+'-real'))
    shutil.copyfile(HERE/wrapper, path)
    path.chmod(0o700)


def setup(args):
    remote = Path(os.environ.get('MAKEPAD_REMOTE_LIB',
        HOME/'.cargo/git/checkouts/makepad-ca508cd9233d0b39/0a20972/libs/remote')).resolve()
    relax = Path(os.environ.get('RELAX_BIN', HOME/'.local/bin/relax')).resolve()
    std = Path(os.environ.get('RELAX_STD', HOME/'.local/share/relax-std')).resolve()
    for f in (relax, remote/'Cargo.toml', std):
        if not f.exists():
            sys.exit(f"Missing {f}. Use the matching installed JIT and Makepad Remote library.")
    if sys.platform != 'darwin':
        sys.exit("This runner targets the supplied macOS app.")
    if args.occt_libs and (args.case != 'electronics' or not args.occt_libs.is_dir()):
        sys.exit("--occt-libs requires electronics and an existing directory.")
    if args.case == 'electronics' and not (args.occt_libs or
            Path('/opt/homebrew/opt/opencascade/lib/libTKDESTEP.8.0.dylib').exists()):
        sys.exit("Supply the matching existing OCCT libraries with --occt-libs.")
    rev = Path(tempfile.mkdtemp(prefix='solid-review.', dir='/tmp'))
    print(f"Disposable run in {rev}", flush=True)
    for folder in ('runner/src', 'app/out', 'home/.cargo', 'tmp', 'relax', 'rt', 'remote',
                   'target', 'logs', 'evidence', 'provision'):
        (rev/folder).mkdir(mode=0o700, parents=True, exist_ok=True)
    app = rev/'app'
    clone(ROOT/'bin', app/'bin')
    for name in ('solid-studio', 'solid-mcp', 'solid-occt-cli'):
        f = app/'bin'/name
        print(name, hashlib.sha256(f.read_bytes()).hexdigest(), flush=True)
    if args.case == 'stock':
        clone(ROOT/'projects', app/'projects')
        clone(ROOT/'out/samples', app/'out/samples')
    else:
        (app/'projects').mkdir()
        subprocess.run([sys.executable, str(REVIEW/'fixtures.py'), str(app/'qa')], check=True)
        wrap(app, 'solid-mcp', 'recorder.py')
        if args.case in ('dimensions','fdm-controls'):
            sys.dont_write_bytecode = True
            sys.path.insert(0, str(REVIEW))
            import fixtures
            for length in (140,141,200,250,251):
                fixtures.write_mesh(app/'qa'/f'bar{length}.stl', fixtures.box(0,0,0,length,16,4))
            shutil.copyfile(app/'qa/bar200.stl', app/'qa/ui200.stl')
        if args.case == 'electronics':
            subprocess.run([sys.executable, str(REVIEW/'electronics.py'),
                            str(app/'qa/e04.step')], check=True)
            if args.occt_libs:
                (rev/'provision/libs').symlink_to(args.occt_libs.resolve(), target_is_directory=True)
                wrap(app, 'solid-occt-cli', 'occt.sh')
    shutil.copyfile(HERE/'main.rs', rev/'runner/src/main.rs')
    (rev/'runner/Cargo.toml').write_text(
        '[package]\nname="studio-walk"\nedition="2021"\nversion="0.1.0"\n'
        '[dependencies]\nmakepad-remote={path='+json.dumps(str(remote))+'}\n')
    env = dict(REV=str(rev), DRIVER='1', PATH='/usr/bin:/bin:/usr/sbin:/sbin',
               LANG='en_US.UTF-8', HOME=str(rev/'home'), TMPDIR=str(rev/'tmp'),
               CARGO_NET_OFFLINE='true', CARGO_HOME=str(rev/'home/.cargo'),
               CARGO_TARGET_DIR=str(rev/'target'), RELAX_HOME=str(rev/'relax'),
               RELAX_STD=str(std), RUSTUP_HOME=str(HOME/'.rustup'),
               XDG_RUNTIME_DIR=str(rev/'rt'), MAKEPAD_REMOTE_REGISTRY=str(rev/'remote'),
               MAKEPAD_HIDE_WINDOWS='1', MAKEPAD_NO_FOCUS='1', SOLIDWORKS_HOME=str(app),
               SOLID_WORKSPACE=str(app), SOLID_PROJECTS_ROOT=str(app/'projects'))
    return rev, relax, env


def sequence(case):
    if case == 'fdm-controls':
        return ['start G01 --load %APP%/qa/rev2/part.stl --stage ship --commit-all --export-units',
                '~2350', 'connect', '~830', '+G01', 'stop',
                'start G02 --stage hub','~2100','connect','~400','!hub_cad_input',
                'text t=%APP%/qa/ui200.stl wait=1','!btn_hub_new_proj','~770','+G02',
                '!stage_btn_adapt','~420','!btn_proc_fdm','~1150','+G03',
                '!btn_review_cta','~650','+G04','!stage_btn_ship','~3500','+G05',
                '!btn_ship_commit_all','~310','!btn_ship_export','~4250','+G06',
                '!btn_ship_view_bom','~300','+G07','stop']
    if case == 'dimensions':
        result = []
        for i, src in enumerate(['bar140','bar141','bar200','bar250','bar251','rev1/part','rev2/part'],1):
            tag = 'F%02d'%i
            flags = '--load %APP%/qa/'+src+'.stl --stage ship --commit-all --export-units'
            result.extend(['start '+tag+' '+flags, '~2100', 'connect', '~880', '+'+tag, 'stop'])
        result.extend(['start F08 --stage hub','~2100','connect','~400','!hub_cad_input',
                       'text t=%APP%/qa/ui200.stl wait=1','!btn_hub_load','~550','+F08',
                       '!stage_btn_ship','~3200','+F09','!btn_ship_commit_all','~230',
                       '!btn_ship_export','~3300','+F10','stop'])
        return result
    if case == 'after-startup':
        result = []
        tests = json.loads((HERE/'startup-cases.json').read_text())
        for i, actions in [
            (5, ['!btn_chip_2', '~1900']),
            (13, ['!btn_subtab_wall', '~380', '!btn_subtab_fit', '~540',
                  '!btn_fit_try_sweep', '~1000']),
            (14, ['!btn_ship_export', '~2750']),
            (16, ['!btn_ship_dispatch_print', '~1720'])]:
            tag = 'E%02d'%i
            result.extend(['start '+tag+' '+tests[i-1][1], '~2550', 'connect',
                           '~1150', '+'+tag+'a', *actions, '+'+tag+'b', 'stop'])
        return result
    if case == 'startup':
        result = []
        tests = json.loads((HERE/'startup-cases.json').read_text())
        for i, (title, flags) in enumerate(tests, 1):
            tag = 'D%02d'%i
            result.extend(['start '+tag+' '+flags, '~2550', 'connect', '~1150', '+'+tag, 'stop'])
        return result
    commands = json.loads((REVIEW/'actions.json').read_text())['commands']
    run, before, last = {
        'stock': ('C', '604', '611'), 'mechanical': ('B', '428', '466'),
        'electronics': ('B', '531', '552')}[case]
    rows = commands[run]
    start = next(i for i,r in enumerate(rows) if r.get('frame') == before)
    end = next(i for i,r in enumerate(rows) if r.get('frame') == last)
    result = ['start replay --stage hub','~2100','connect','~390','+000-hub']
    result.extend(r['action'] for r in rows[start+1:end+1])
    result.append('~2000')
    return result


def trace_writes(rev, done):
    # Poll only the three changing documents in the private release folder.
    seen = {}
    plate_stamps = {}
    captures = rev/'measurements'
    captures.mkdir()
    with (rev/'writes.jsonl').open('w') as log:
        while not done.is_set():
            for folder in (rev/'app/projects').glob('*.solidproj/04_ship'):
                for plate in folder.glob('02_fdm/ui200*.gcode'):
                    try:
                        m = plate.stat()
                        if m.st_mtime_ns == plate_stamps.get(plate):
                            continue
                        raw = plate.read_bytes()
                        if m.st_size == len(raw) and m.st_size:
                            (captures/(str(m.st_mtime_ns)+'.bin')).write_bytes(raw)
                            plate_stamps[plate] = m.st_mtime_ns
                    except FileNotFoundError:
                        pass
                for item in ('manifest.json', 'units_manifest.json', '01_bom/procurement_bom.csv'):
                    f = folder/item
                    try:
                        stamp = f.stat().st_mtime_ns
                        if stamp == seen.get(f):
                            continue
                        raw = f.read_bytes()
                    except FileNotFoundError:
                        continue
                    change = dict(file=str(f.relative_to(rev)), mtime_ns=stamp,
                                  sha256=hashlib.sha256(raw).hexdigest(),
                                  contents=raw.decode('utf-8','replace'))
                    print(json.dumps(change,ensure_ascii=False),file=log,flush=True)
                    seen[f] = stamp
            done.wait(.01)


def replay(args):
    import resource
    resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
    rev, relax, env = setup(args)
    os.environ.update(REV=str(rev), DRIVER='1')
    sys.dont_write_bytecode = True
    import drive
    log = rev/'logs/control1'
    pipe = rev/'cmd1'
    os.mkfifo(pipe, 0o600)
    fd = os.open(pipe, os.O_RDWR)
    done = threading.Event()
    observer = threading.Thread(target=trace_writes, args=(rev, done), daemon=True)
    with log.open('wb') as sink:
        worker = subprocess.Popen([str(relax), 'run', 'studio-walk'], cwd=rev/'runner',
                                  stdin=fd, stdout=sink, stderr=sink, env=env)
        observer.start()
        try:
            deadline = time.monotonic()+100
            while 'READY\n' not in log.read_text(errors='replace'):
                if worker.poll() is not None or time.monotonic() > deadline:
                    raise RuntimeError(log.read_text(errors='replace')[-1400:])
                time.sleep(.1)
            if args.case == 'dimensions':
                block = []
                for action in sequence(args.case):
                    block.append(action)
                    if action == 'stop':
                        drive.many(block)
                        name = block[0].split()[1]
                        block = []
                        if name in ('F06','F07'):
                            clone(rev/'app/out/deliverables/part_stl', rev/name)
            else:
                drive.many(sequence(args.case))
            print("Replay captures:",len(list((rev/'evidence').glob('*.png'))),flush=True)
        finally:
            done.set()
            observer.join(timeout=2)
            if worker.poll() is None:
                # The JIT runner reaps only the child it started, including on failure.
                os.write(fd,b'exit\n')
            os.close(fd)
            worker.wait(timeout=100)
    print(f"Inspect {rev}/evidence, {rev}/logs, {rev}/writes.jsonl and {rev}/app/projects")


if __name__ == '__main__':
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('case', choices=('stock', 'mechanical', 'electronics', 'startup', 'after-startup', 'dimensions', 'fdm-controls'))
    ap.add_argument('--occt-libs', type=Path, help="Directory with existing OCCT 8.0.2 dylibs and dependencies")
    replay(ap.parse_args())
