#!/usr/bin/env python3
"""Supplemental control. Send a disposable m03 to the shipped engine, independently of Studio."""
import json, os, subprocess, sys
from pathlib import Path


def run(exe, stl, work):
    exe = Path(exe).resolve(strict=True)
    source = Path(stl).resolve(strict=True)
    work = Path(work).absolute()
    work.mkdir(exist_ok=False,parents=True)
    env = os.environ.copy()
    for p in ('out','tmp','home','projects'):
        (work/p).mkdir()
    env.update(SOLIDWORKS_HOME=str(work),SOLID_WORKSPACE=str(work),
               SOLID_PROJECTS_ROOT=str(work/'projects'),HOME=str(work/'home'),
               TMPDIR=str(work/'tmp'),PATH='/usr/bin:/bin:/usr/sbin:/sbin')
    requests = [
        dict(jsonrpc='2.0',id=1,method='initialize',params=dict(protocolVersion='2024-11-05',capabilities={},clientInfo=dict(name='studio-review',version='1'))),
        dict(jsonrpc='2.0',method='notifications/initialized'),
        dict(jsonrpc='2.0',id=2,method='tools/list',params={})]
    def call(method, **params):
        requests.append(dict(jsonrpc='2.0',id=len(requests),method='tools/call',params=dict(name=method,arguments=params)))
    call('cad_load_assembly',path=str(source),batch_qty=200)
    for part in ('m03_01','m03_part_02'):
        call('fea_size_wall_anisotropic',part_id=part,load_n=9.81,target_fos=2.5,max_deflection_mm=1.0)
    # Explicit process overrides in the engine's namespace.
    for case, overrides in (('sls',['sls_mjf']*3),('mix',['sla','cnc','sls_mjf'])):
        call('export_process_deliverables',assembly_path=str(source),batch_qty=200,
             unit_overrides={'m03_part_%02d'%n:proc for n,proc in enumerate(overrides,1)},
             out_dir=str(work/case),material_id='pc_abs')
    req=''.join(json.dumps(q,ensure_ascii=False)+'\n' for q in requests).encode()
    (work/'request.jsonl').write_bytes(req)
    result=subprocess.run([str(exe)],input=req,capture_output=True,cwd=work,env=env,check=False)
    (work/'response.jsonl').write_bytes(result.stdout)
    (work/'err.txt').write_bytes(result.stderr)
    print('exit',result.returncode)
    for s in result.stdout.splitlines():
        x=json.loads(s)
        if x.get('id',0)<3:continue
        d=x.get('result',{})
        msg=(d.get('content')or [{}])[0].get('text','')
        try:
            value=json.loads(msg)
        except ValueError:
            value={}
        print(x['id'], d.get('isError',False),{k:v for k,v in value.items() if k in
              ('total_files','cnc_drawing_pdf_count','sla_ctb_count','sls_3mf_count','all_validated','load_n','dial_gauge_deflection_mm')} or msg[:100])
    result.check_returncode()


if __name__=='__main__':
    if len(sys.argv)!=4:
        raise SystemExit('Usage: python3 control.py SOLID_MCP PATH_TO_M03_STL NEW_OUTPUT_DIRECTORY')
    run(*sys.argv[1:])

