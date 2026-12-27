#!/usr/bin/env python3
"""Offline evidence verification. Reads only local files. Python 3.9+ standard library."""
import argparse
from collections import Counter
import csv
from functools import lru_cache
import hashlib
from html.parser import HTMLParser
import json
from pathlib import Path
import re
import struct
from urllib.parse import unquote, urlsplit

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
FLAGS = set("""load stage process submode subtab shipview pin fix-fit commit-all part material cooling
               peel color load-kg view batch export-units scope optimize dispatch-print sla-beat sla-layer""".split())


def read(name):
    return json.loads((HERE/name).read_text(encoding='utf-8'))


@lru_cache(maxsize=None)
def digest(path):
    result = hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda:f.read(512*1024),b''):
            result.update(chunk)
    return result.hexdigest()


def check(value, label):
    if not value:
        raise ValueError(label)


class Links(HTMLParser):
    def __init__(self):
        super().__init__()
        self.links = []
        self.ids = set()
        self.events = set()

    def handle_starttag(self,tag,attrs):
        pairs = dict(attrs)
        for k in ('href','src'):
            if pairs.get(k):
                self.links.append(pairs[k])
        if 'data-event' in pairs:
            self.events.add(pairs['data-event'])
        if 'id' in pairs:
            check(pairs['id'] not in self.ids, ('duplicate id',pairs['id']))
            self.ids.add(pairs['id'])


def links(data,html,public_only):
    parser = Links()
    parser.feed(html)
    parser.close()
    check(parser.events <= set(data['events']), 'engine links')
    destinations = set(data['docids']) | {f['id'] for f in data['frames']} | {'decisions','tour','issues'}
    refs = []
    for path in HERE.glob('*.md'):
        refs.extend(re.findall(r'\]\(([^)\n]+)\)',path.read_text(encoding='utf-8')))
    for adr in data['decisions']:
        refs.extend('../../ux/ld/'+file for file in adr['designs'])
        refs.append('../../product/PRD_AND_ADR.md#L'+str(adr['line']))
    resolved = set()
    for raw in set(refs+parser.links):
        u = urlsplit(raw)
        check(not u.scheme and not u.netloc and not u.path.startswith('/'), ('nonlocal path',raw))
        p = (HERE/unquote(u.path or 'walkthrough.html')).resolve()
        if public_only and not p.is_relative_to(HERE):
            continue
        check(p.is_relative_to(ROOT) and p.is_file(), ('missing target',raw))
        if p.name=='walkthrough.html' and u.fragment:
            check(u.fragment in destinations,('unknown screen or page',raw))
        elif u.fragment.startswith('L'):
            check(1<=int(u.fragment[1:])<=len(p.read_bytes().splitlines()), ('line number', raw))
        resolved.add(raw)
    check(len(data['decisions'])==24 and sum(len(t['designs']) for t in data['decisions'])==31, 'ADR and LD totals')
    check(Counter(t['status'] for t in data['decisions'])=={'Working':1,'Gap':2,'Partial':6,'Blocked':15},'verdict totals')
    if not public_only:
        lines = (ROOT/'docs/product/PRD_AND_ADR.md').read_text().splitlines()
        for a in data['decisions']:
            check(lines[a['line']-1].startswith('### ADR-'+a['id']), ('wrong decision',a['id']))
    print('OK  24 ADRs / 31 references /',len(resolved),'distinct targets /',len(data['tour']),'guided stops')


def images(data,actions,start,dim):
    expected = dict(actions['frames'])
    for run in (start['D'],start['E'],dim['F'],dim['G']):
        expected.update(run['frames'])
    seen = {p.stem for p in (HERE/'frames').glob('*.png')}
    catalog = {f['id']:f for f in data['frames']}
    check(seen==set(expected)==set(catalog) and len(seen)==len(data['frames'])==650,'capture roster')
    check(len(set(data['tour']))==36 and set(data['tour'])<=seen,'guided route')
    for id,item in expected.items():
        path = HERE/'frames'/(id+'.png')
        with path.open('rb') as f:
            header = f.read(24)
        c = catalog[id]
        check(header.startswith(b'\x89PNG\r\n\x1a\n') and list(struct.unpack('>II',header[16:]))==c['px']==item['px'],id+' PNG header')
        check(path.stat().st_size==item['size'] and digest(path)==item['sha256']==c['sha'],id+' image changed')
        check(c['name'] and c['chapter'] and c['adr'] and all(1<=int(n)<=24 for n in c['adr']),id+' metadata')
        check(all(k in data['events'] for k in c.get('events',[])),id+' event')
    for adr in data['decisions']:
        check(all(adr['id'] in catalog[f]['adr'] for f in adr['frames']),adr['id']+' mapping')
    check(len(actions['frames'])==609 and sum(n['semantic_trees']for n in actions['summary'].values())==661,'main coverage')
    rows=[a for v in actions['commands'].values()for a in v]
    clicks=Counter(a['action'][1:]for a in rows if a['action'].startswith('!'))
    check(len(clicks)==256 and clicks=={k:v['clicks']for k,v in actions['controls'].items()},'control map')
    check(sum(clicks.values())==787 and sum('diagnostic'in r for r in rows if r['action'].startswith('!'))==2,'main clicks')
    check({v['frame'] for v in rows if 'frame'in v}==set(actions['frames']),'main screen trace')
    for k in 'DE':
        rows.extend(a for v in start[k]['launches'] for a in v['actions'])
    for k in 'FG':
        rows.extend(dim[k]['actions'])
    check(sum(v['action'].startswith('start ') for v in rows)==40,'launch count')
    check(sum(v['action'].startswith('!') for v in rows)==807,'semantic clicks')
    limits=actions['resize_diagnostics']
    check(not limits['1168']['during'] and all(limits[k]['during']for k in ('1167','1152','1024')),'resize boundary')
    check({r[0] for r in read('materials.json')}=={str(i)+'/50' for i in range(1,51)},'materials')
    print('OK  650 original PNG hashes and dimensions / 40 launches / 256 control IDs / 807 semantic clicks')


def mcp(data,events):
    e=events['events']
    check(len(e)==449 and sum(bool(v['is_error']) for v in e.values())==175,'response counts')
    calls=[v for v in e.values()if v['tool'] not in ('initialize','tools/list')]
    check(len(calls)==434 and len({v['tool']for v in calls})==18,'tool response coverage')
    check(data['events']==dict(e,unanswered=events['unanswered'][0]),'viewer engine record')
    tools=events['tools']
    check(len(tools['names'])==65 and tools['missed_by_parser']==['drawing_export_iso_2d_pdf'],'handshake')
    check(len(events['unanswered'])==1 and events['unanswered'][0]['tool']=='mdo_recommend_process_mix'
          and events['unanswered'][0]['direct_replay']['exit_code']==101,'advisor exit')
    check(all(e[k]['reply']['error_code']=='no_active_project' for k in ('A9','A12','B37')),'engine saves')
    check(all('already exists' in e[k]['reply'] for k in ('B17','B99')),'two creators')
    check(all(e[k]['arguments']['first_batch']==200 and e[k]['reply']['initial_batch']==100 for k in ('B5','B20','B102')),'batch contract')
    check(all(e[k]['reply']['load_n']==19.62 and e[k]['reply']['target_fos']==2.0 for k in ('A232','A250','A301','A303')),'force contract')
    check(e['A250']['arguments']['load_kg']==20 and e['A232']['arguments']['load_kg']==1,'force inputs')
    check(e['B47']['reply']['clash_count_pre']==0 and e['B51']['reply']['clash_count_pre']==1
          and e['B53']['reply']['every_frame_zero_penetration'],'gap and overlap')
    check(e['B70']['reply']['part_count']==40 and e['B71']['reply']['bbox_max_mm']==[3,2,1],'load controls')
    check(e['B84']['is_error'] and 'Failed creating' in e['B84']['reply'],'output failure')
    check(e['B107']['reply']['pre_fix_yield_pct']==5.4 and e['B101']['is_error'],'STEP helper')
    check(all(e[k]['reply']['after_volume_cm3']==42.7774 for k in ('B119','B123')),'subshape edits')
    check(all(e[k]['reply']['status']=='rejected_build_volume' for k in ('B16','B138')),'virtual queue')
    check(all(e[k]['reply']['printer_profile']=='bambu_x1c' for k in ('A285','B13','B15','B16','B138')),'printer profiles')
    check(e['B137']['arguments']['batch_qty']==1000 and not e['A287']['reply']['all_validated'],'release replies')
    check(all('unit_overrides' not in v['arguments'] for v in calls if v['tool']=='export_process_deliverables'),'override omission')
    check(len([v for v in calls if v['is_error']and v['tool']in ('mold_simulate_packing_cooling','mold_verify_undercut_ejector')])==138,'cooling failures')
    print('OK  449 recorded main replies / 1 unanswered call / 65 tools / save, fit, CAD, dispatch and export comparisons')

def outputs(d,actions):
    p=d['packs']
    def hashes(frame):
        return {k:v['sha256']for k,v in p[frame]['files'].items()}
    check(len(p)==21,'package count')
    for n,item in p.items():
        check(sum(q['size']for q in item['files'].values())==item['observed_bytes'],n+' package size')
    before,after=hashes('605'),hashes('606')
    check(len(before)==7 and len(after)==28 and before.items()<=after.items(),'steel project additions')
    check(p['606']['extracts']['manifest.json']['assembly_name']=='drone_gimbal_3part','substituted package')
    check(len(d['sample_projects'])==3 and all(x['after_ui']['active_part_id'].startswith('drone_')
          and x['original_project_sha256']==x['after_project_sha256'] for x in d['sample_projects'].values()),'three fallback opens')
    check(hashes('416')==hashes('422') and len(hashes('422'))==21,'draft vs formal drone')
    for n in ('350','353'):
        m=p[n]['extracts']['manifest.json']
        check(not m['all_validated'] and m['pending_parts']==28 and m['release_gates_passed']==7 and
              m['batch_assembly_yield_pct']==99.1 and len(m['files'])==110 and len(p[n]['files'])==118,n+' robot manifest')
        check(sum(not item['validated']for item in m['files'])==9,n+' invalid file count')
        check(all(p[n]['files'][x['relative_path']]['sha256']==x['sha256'] for x in m['files']),n+' index hashes')
    check('正式' in actions['frames']['353']['ui']['receipt_1'],'formal label')
    rows=list(csv.reader(p['353']['extracts']['01_bom/procurement_bom.csv']))[1:]
    check(sum(int(row[2])for row in rows)==28 and round(sum(float(row[6])for row in rows),2)==6055.21,'robot BOM')
    check('PET-CF' in p['353']['powder_archive']['profile']['material'],'powder material')
    check('fdm' in p['444']['extracts']['01_bom/procurement_bom.csv'][1]
          and not any(k.startswith('06')and k.endswith('.3mf')for k in hashes('444')),'mechanical export')
    history=d['write_history']['551']
    check([e['schema']for e in history[3:]]==['CSV','CSV','3.0','2.4','2.4'],'two publishers')
    check(all(p['589']['extracts'][k]['batch_qty']==1000 for k in ('manifest.json','units_manifest.json')),'stale batch')
    check(all(p[n]['extracts']['plate.json']['plate_hash']==p[n]['extracts']['plate.json']['gcode_hash']
              ==p['491']['extracts']['plate.json']['gcode_hash'] for n in ('488','491')),'plate hashes')
    steel=[v for k,v in hashes('569').items()if k.endswith('.stl')]
    check(len(steel)>=2 and len(set(steel))==1,'identical edited STLs')
    oc=d['occt']
    check(oc['e04']['brep_valid'] and oc['e04']['solid_count']==4,'incoming electronics STEP')
    check(all(oc[n]['solid_count']==4 and oc[n]['volume_cm3']==42.7774 for n in ('e04-base','e04-lid','e04-output')),'edited STEP')
    check(not oc['control-cnc']['brep_valid'],'CNC round trip')
    check({c['parts'][1]['volume_cm3'] for c in oc['cache'].values()}=={10.2248,15.1568},'cache test')
    edits=d['process_edits']
    def distinct(ids,name):
        return len({edits[n][name]['sha256']for n in ids})
    check(distinct(('191','193','195'),'left_finger_a_cnc_r3.stl')==1,'CNC variants')
    for name in ('base_body_dfm.stl','base_link_mold_dfm.stl'):
        check(distinct(('249','251','253'),name)==1 and distinct(('249','257'),name)==2,'DFM variants')
    mix=d['engine_only']['mix']
    check(mix['extracts']['manifest.json']['all_validated'],'engine mixed override')
    check(struct.unpack_from('<IIII',bytes.fromhex(mix['ctb']['first_112_bytes_hex']),40)==(115,100,112,96)
          and mix['extracts']['05_sla/sla_exposure_spec.json']['parts'][0]['total_layers_50um']==783,'layer records')
    check(d['engine_only']['sls']['powder_archive']['triangles']==536,'SLS control')
    for filename,sample,source in (
        ('353-robot-assembly.pdf',p['353'],'07_assembly/assembly_guide_a4.pdf'),
        ('444-mechanical-assembly.pdf',p['444'],'07_assembly/assembly_guide_a4.pdf'),
        ('control-cnc-drawing.pdf',mix,'04_cnc/m03_part_02_iso_drawing.pdf')):
        check(digest(HERE/'documents'/filename)==sample['files'][source]['sha256'],filename+' sample')
    print('OK  21 inventories / 3 PDF samples / 7→28 project files / 9 invalid robot files / machined and printed controls')


def followups(start,dim):
    cases=read('harness/startup-cases.json')
    check(FLAGS==set(re.findall(r'--([a-z-]+)',json.dumps(cases))),'startup flag coverage')
    launches=start['D']['launches']
    check(len(launches)==16 and all(not t['calls'] and t['tools_count']==65 for t in launches),'startup handshake')
    check(sum(len(t['calls']) for t in start['E']['launches'])==7,'paired startup controls')
    check(start['E']['last_queue'][0]['status']=='rejected_build_volume','third rejected job')
    f,g=dim['F'],dim['G']
    check([f['packages']['bar%d_stl'%length]['gcode']['span_xy_mm'][0]for length in (140,141,200,250,251)]
          ==[139.58,109.58,109.58,109.37,83.37],'path length discontinuity')
    check(f['packages']['F06']['gcode']['sha256']==f['packages']['F07']['gcode']['sha256']
          !=g['packages']['part_stl']['gcode']['sha256'],'same filename, changed geometry')
    check(f['packages']['F07']['gcode']['layers']==10 and g['packages']['part_stl']['gcode']['layers']==90,'stale layer count')
    check([(v['span_xy_mm'][0],v['layers']) for v in g['changes']]==[(109.58,8),(199.58,20)]*2,'G write history')
    released=next(v for k,v in g['packages'].items()if k.endswith('.solidproj'))['gcode']
    check(g['changes'][-1]['sha256']==released['sha256']==released['embedded_plate_sha256'],'final embedded plate')
    replay=read('replays.json')['cases']
    check(len(replay)==3 and sum(t['captures'] for t in replay.values())==69,'replay counts')
    for case,count,version in (('stock',28,'3.0'),('mechanical',25,'3.0'),('electronics',26,'2.4')):
        item=next(iter(replay[case]['packages'].values()))
        check(len(item['files'])==count and str(item['manifest']['schema_version'])==version,case+' replay')
    print('OK  23 startup options / 3 rejected virtual jobs / 10 vs 90 layers / dual scale writes / 3 repeat runs')



def sessions_and_cases(data,public_only):
    proof=read('sessions.json')
    check(len(proof['sessions'])==40 and all('unix_wait_status(0)' in s['shutdown'] for s in proof['sessions']), 'child processes')
    check(proof['device']['backend']=='metal' and not proof['device']['software'], 'Metal device')
    check(not proof['window']['w'][0]['key'] and len(proof['input_library_sha256'])==138, 'remote surface and meshes')
    with (HERE/'findings.csv').open(encoding='utf-8-sig',newline='') as f:
        issues=list(csv.DictReader(f))
    check(len(issues)==58 and issues==data['issues'], 'CSV vs viewer')
    check(Counter(i['priority'] for i in issues)=={'P0':41,'P1':17}, 'priority totals')
    roster={frame['id']for frame in data['frames']}
    decisions={'ADR-'+adr['id']for adr in data['decisions']}
    check(len(set(i['id']for i in issues))==len(issues),'issue IDs')
    for i in issues:
        check((HERE/i['chapter']).is_file() and set(i['decisions'].split(', '))<=decisions, i['id']+' chapter')
        check(i['frames']=='control' or set(i['frames'].split())<=roster, i['id']+' evidence')
        check(i['walkthrough'].split('#')[1]in roster|{'chapter-5'}, i['id']+' walkthrough')
        if not public_only:
            name,n=i['location'].split(':')
            check((ROOT/name).is_file() and 1<=int(n)<=len((ROOT/name).read_bytes().splitlines()),i['id']+' source')
    print('OK  40 clean app exits / 138 matching input hashes / 58 findings mapped to evidence and acceptance tests')


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--evidence-only',action='store_true',help="Skip external workspace links and original-file checks")
    args=ap.parse_args()
    for name,expected in read('checksums.json').items():
        path=(HERE/name).resolve()
        check(path.is_relative_to(HERE) and digest(path)==expected,('changed review file',name))
    html=(HERE/'walkthrough.html').read_text()
    data=json.loads(html.split('<script id="catalog" type="application/json">',1)[1].split('</script>',1)[0])
    actions=read('actions.json')
    evidence=read('artifacts.json')
    start=read('startup.json')
    dim=read('dimensions.json')
    links(data,html,args.evidence_only)
    images(data,actions,start,dim)
    sessions_and_cases(data,args.evidence_only)
    mcp(data,read('engine-events.json'))
    outputs(evidence,actions)
    followups(start,dim)
    if not args.evidence_only:
        for key in ('original_project_files_sha256','reviewed_sha256','additional_references_sha256'):
            mismatches=[name for name,expected in evidence[key].items()if not (ROOT/name).is_file() or digest(ROOT/name)!=expected]
            check(not mismatches,('workspace has changed since the review',mismatches[:5]))
        check(len(evidence['original_project_files_sha256'])==193 and len(evidence['reviewed_sha256'])==23,'baseline totals')
        print('OK  193 project files and 23 originals unchanged / cited references match the recorded snapshot')
    print('Evidence verified. This checks the recorded observations and references, not production readiness.')


if __name__=='__main__':
    main()
