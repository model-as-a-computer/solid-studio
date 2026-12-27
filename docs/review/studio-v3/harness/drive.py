from pathlib import Path
import os,time,json,sys,fcntl,re
r=Path(os.environ['REV'])
n=os.environ.get("DRIVER","1")
s=r/"logs"/("control"+n)
save=r/'evidence'
trace=r/'trace.jsonl'
def send(action, seconds=45):
    if "\n" in action:raise ValueError(action)
    k=os.open(r/('cmd'+n),os.O_WRONLY|os.O_NONBLOCK)
    begin=time.monotonic()
    with open(s,'rb') as f:
        f.seek(0,2)
        os.write(k,(action+'\n').encode())
        os.close(k)
        ans=b''
        while not ans.endswith(b'DONE\n'):
            now=f.read()
            ans+=now
            if time.monotonic()-begin>seconds:raise TimeoutError((action,ans[-200:]))
            if not now: time.sleep(.016)
    return ans[:-5].decode(errors="replace").strip()
def tree():
    return json.loads(send('ui json=1'))['trees'][0]['nodes']
def expand(actions):
    for s in actions:
        if s.startswith('+'):
            n=s[1:]
            yield 'settled'
            yield '?'+n+' ui json=1'
            yield '@'+n
        else:yield s
def many(actions):
 with (r/'session.lock').open('w') as lock:
    fcntl.flock(lock,fcntl.LOCK_EX)
    for action in expand(actions):
        line=action.strip()
        if line.startswith('!'):
            target=line[1:]
            items=[i for i in tree() if 'offscreen' not in i['states'] and (i['path'].split('.')[-1]==target or i['name']==target)]
            if len(items)!=1: raise ValueError((target,len(items),[i['name'] for i in items][:5]))
            x,y,w,h=items[0]['bounds']
            if w<=0 or h<=0: raise ValueError(items[0]['path'])
            line='click x=%.2f y=%.2f wait=1'%(x+w/2,y+h/2)
        if not line or line.startswith('//'):continue
        kind=label=None
        a=line.split()
        if re.fullmatch('[0-9]+[.0-9]* +[0-9]+[.0-9]*',line):line='click x='+a[0]+' y='+a[1]+' wait=1'
        elif line.startswith('@'):
            kind='capture'
            label=a[0][1:]
            if (save/(label+'.png')).exists():raise FileExistsError(label)
            line='grab out='+str(save/(label+'.png'))+' scale='+(a[1]if len(a)>1 else '1')
        elif line.startswith('?'):
            kind='tree';label=a[0][1:];line=' '.join(a[1:]) or 'ui json=1'
        elif line.startswith('~'):line='sleep '+line[1:]
        elif line.startswith('double '): line='mouse k=dblclick x='+a[1]+' y='+a[2]+' wait=1'
        elif line.startswith('scroll '):line='mouse k=scroll x='+a[1]+' y='+a[2]+' dy='+a[3]+' dx=0 wait=1'
        line=line.replace('%APP%',str(r/'app'))
        t=time.monotonic()
        resp=send(line)
        dur=round((time.monotonic()-t)*1000)
        if kind=='tree':(save/(label+'.ui')).write_text(resp)
        with trace.open('a') as f:
            f.write(json.dumps(dict(time_ns=time.time_ns(),action=action,request=line,result=resp[:280],label=label or '',duration_ms=dur),ensure_ascii=False)+'\n')
        if line.startswith('sleep') or line=='settled' or (kind=='tree' and resp.startswith('{"trees":')): continue
        if kind=='tree':print(label,'UI',len(resp),resp[:110])
        elif kind=='capture':print(label,resp.split('"sz":')[-1][:61])
        elif resp.startswith('{"ok":1') or resp.startswith('{"ok":true'):continue
        elif resp not in ('','{"ok":1}','{"ok":true}'): print(line[:64],resp[:320])
if __name__=='__main__':many(sys.stdin.read().splitlines())
