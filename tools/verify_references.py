"""Cross-check spreadsheet values and the archived dependency tree after a move."""
from hashlib import sha256
import json
import shutil
import zipfile
from xml.sax.saxutils import escape

from verify_controls import view, portable
from verify_robot import require


def inputs(root, qa):
    # baseline.xls is a two-sheet BIFF8 test book, written from synthetic
    # rows with xlwt 1.3.0. No supplier documents or scripts are included.
    src = qa / "history"
    src.mkdir()
    shutil.copyfile(root/"tools/fixtures/baseline.xls",src/"parts.xls")
    shutil.copytree(qa/"chain",src/"chain")
    shutil.copyfile(qa/"e04.step",src/"cabinet.step")
    shutil.copyfile(qa/"chain/part.stl",qa/"module.stl")
    (src/"invalid.xls").write_bytes(b"plain text is not a workbook")
    content="http://schemas.openxmlformats.org/package/2006/content-types"
    relations="http://schemas.openxmlformats.org/package/2006/relationships"
    doc="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    spreadsheet="http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    with zipfile.ZipFile(src/"second list.xlsx","x",compression=zipfile.ZIP_DEFLATED) as file:
        file.writestr("[Content_Types].xml",f'<Types xmlns="{content}">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/>'
            '<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
            '<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>')
        for path,target,kind in [("_rels/.rels","xl/workbook.xml","officeDocument"),
                                 ("xl/_rels/workbook.xml.rels","worksheets/sheet1.xml","worksheet")]:
            file.writestr(path,f'<Relationships xmlns="{relations}"><Relationship Type="{doc}/{kind}" Target="{target}" Id="rId1"/></Relationships>')
        file.writestr("xl/workbook.xml",f'<workbook xmlns="{spreadsheet}" xmlns:r="{doc}">'
                      '<sheets><sheet name="Vendor" sheetId="1" r:id="rId1"/></sheets></workbook>')
        rows=[]
        for i,values in enumerate([("Part","Quantity","Material"),("module",1,"PETG"),("No qty",None,"TPU"),
                                   ("Fractional",1.5,"Nylon"),("Excess",-1,"Test"),("Clip",2,"SUS")],1):
            row=[]
            for column,value in zip("ABC",values):
                if value is None:
                    continue
                if isinstance(value,str):
                    row.append(f'<c r="{column}{i}" t="inlineStr"><is><t>{escape(value)}</t></is></c>')
                else:
                    row.append(f'<c r="{column}{i}" t="n"><v>{value}</v></c>')
            rows.append(f'<row r="{i}">{"".join(row)}</row>')
        file.writestr("xl/worksheets/sheet1.xml",f'<worksheet xmlns="{spreadsheet}"><sheetData>{"".join(rows)}</sheetData></worksheet>')


def relocate(workspace):
    # Move the design by itself and remove the original lookup locations.
    package=workspace/"projects/module.solidproj"
    doc=portable(workspace,"module")
    require(len(doc["workspace_revision"]["engineering"]["intent"]["references"])==4,
            "Draft additions not saved as four independent sources")
    copy=workspace/"projects/MovedReferences.solidproj"
    package.rename(copy)
    (workspace/"qa/history").rename(workspace/"qa/moved-inputs")
    (workspace/"qa/module.stl").rename(workspace/"qa/moved-module.stl")
    (workspace/"out/brief_cache").rename(workspace/"out/retired-cache")
    return copy


def verify(workspace, output):
    history = workspace/"qa/moved-inputs"
    old = portable(workspace, "MovedReferences")
    fork = portable(workspace, "ThreeOnly")
    require(fork["parent_project_id"]==old["project_id"] != fork["project_id"],"Bad branch identity")
    original = old["workspace_revision"]
    updated = fork["workspace_revision"]
    require(original["revision"]!=updated["revision"] and original["geometry"]==updated["geometry"] and
            original["engineering"]["part_states"]==updated["engineering"]["part_states"]==[["module","Fdm","Pending"]],
            "Reference check replaced the selected assembly or approved a purchase")
    rows=original["engineering"]["intent"]["references"]
    require([entry["source"] for entry in rows]==["parts.xls","semantic.urdf","cabinet.step","second list.xlsx"] and
            updated["engineering"]["intent"]["references"]==rows[:3], "Removal mutated the original project")
    for bundle, expected in (("MovedReferences",rows),("ThreeOnly",rows[:3])):
        active = workspace/f"projects/{bundle}.solidproj/01_brief/references"
        require({p.name for p in active.iterdir()} == {row["digest"] for row in expected},
                "A detached workbook was copied to the new branch")
        for item in expected:
            folder=workspace/f"projects/{bundle}.solidproj/01_brief/references"/item["digest"]
            for relative,digest in item["files"].items():
                file=folder/relative
                baseline=(history/"chain" if item["source"]=="semantic.urdf" else history)/relative
                require(baseline.read_bytes()==file.read_bytes() and sha256(file.read_bytes()).hexdigest()==digest and
                        (workspace/"out/brief_cache"/digest).read_bytes()==file.read_bytes(),"Changed workbook or dependency")
    historical = portable(workspace, "WithHistory")
    folder = workspace/"projects/WithHistory.solidproj"
    (checkpoint,) = historical["snapshots"]
    source = folder/"snapshots"/checkpoint["file_name"]
    require(sha256(source.read_bytes()).hexdigest() == checkpoint["sha256"] and
            json.loads(source.read_bytes())["workspace_revision"]["engineering"]["intent"]["references"] == rows[:3]
            and historical["workspace_revision"]["engineering"]["intent"]["references"] == rows[1:3]
            and "2 份" in view(output,442)["imp_references"], "Snapshot and active references conflated")
    linked = folder/"01_brief/references"
    require({p.name for p in linked.iterdir()} == {row["digest"] for row in rows[:3]} and
            all(sha256((linked / row["digest"] / rel).read_bytes()).hexdigest() == expected
                for row in rows[:3] for rel,expected in row["files"].items()), "Lost historical dependency")
    front,arm,step,second=rows
    require(front["sheets"]==["本体","补充"] and len(front["rows"])==4 and
            [v["quantity"] for v in front["rows"]]==[2,4,1,1] and front["rows"][0]["attention"] and
            front["rows"][0]["comment"]=="孔边开裂", "BIFF records do not match the workbook")
    require([v["quantity"] for v in second["rows"]]==[1,None,None,None,2] and
            second["rows"][0]["material"]=="PETG","XLSX quantity was invented or rounded")
    require(len(arm["files"])==2 and len(arm["rows"])==4 and len(step["rows"])==4 and
            len({r["geometry_sha256"] for r in step["rows"]})==4, "Assembly context collapsed or duplicated")
    require("无法打开 XLS" in view(output,401)["doc_problem"] and
            "已包含相同资料" in view(output,403)["doc_problem"], "Damaged or duplicate file accepted")
    for i in [402,415]:
        data=view(output,i)
        require("module" in data["doc_f0"] and "数量不符" in data["doc_f0"] and
                "孔边开裂" in data["doc_inspect"] and "补充" not in data["doc_inspect"], "Lost the prior failure evidence")
    for i in [404,418]:
        data=view(output,i)
        require(all("数量未知" in data[f"doc_f{j}"] for j in [1,2,3]) and "ref_locate" not in data,
                "Invalid quantities were linked as approved parts")
    for i in [406,416]:
        data=view(output,i)
        require("同坐标网格" in data["doc_f0"] and "30.00 × 10.00 × 7.00" in data["doc_inspect"] and
                "对应 module" in data["doc_inspect"] and "未匹配" in data["doc_f1"],"URDF placement not compared")
    for i in [408,411]:
        data=view(output,i)
        require("未保存" not in data["btn_document"] and "4 份" not in data["imp_references"],
                "Cancel or undo retained a partial import")
    for i in [410,412,413,414,419,420]:
        data=view(output,i)
        require(("未保存" in data["btn_document"])==(i in {410,412,419}) and
                ("3 份" if i>=419 else "4 份") in data["imp_references"],"Unexpected state after evidence commit")
    return {"workbooks":2,"biff8_quantities":[2,4,1,1],"unresolved_quantities":3,
            "urdf_parts":len(arm["rows"]),"step_parts":len(step["rows"]),
            "moved":len(rows),"branch":len(rows)-1,"next_branch":2,"snapshot_sources":3,"active_parts":len(original["engineering"]["part_states"])}
