from pathlib import Path
import os,json,hashlib,sys,shutil,time
from collections import Counter
r=Path(os.environ["REV"])
dest=r/'packs'/sys.argv[1]; d=r/sys.argv[2]; hashall=int(sys.argv[3])
assert d.resolve().is_relative_to((r/'app').resolve()) and d.is_dir()
dest.mkdir(parents=True,exist_ok=True)
out={"path":str(d.relative_to(r/'app')),"sample_ns":time.time_ns(),"files":{}}
for f in sorted(d.rglob('*')):
 if not f.is_file():continue
 stat=f.stat()
 rel=f.relative_to(d)
 info={"size":stat.st_size, "mtime_ns":stat.st_mtime_ns}
 out["files"][str(rel)]=info
 if stat.st_size<=2000000 or hashall:
    h=hashlib.sha256()
    with f.open("rb") as b:
        for raw in iter(lambda: b.read(256*1024),b""):h.update(raw)
    info["sha256"]=h.hexdigest()
 if stat.st_size<2000000 and f.suffix.lower() in [".csv",".html",".md",".json",".txt",".xml",".pdf",".nc",".svg",".step",".stp",".scad",".py"]:
    (dest/rel.parent).mkdir(parents=True,exist_ok=True)
    shutil.copy2(f,dest/rel)
print(sys.argv[1],len(out["files"]),sum(i["size"]for i in out["files"].values()), Counter(Path(v).suffix for v in out["files"]))
(dest/'inventory.json').write_text(json.dumps(out,indent=1,ensure_ascii=False))

