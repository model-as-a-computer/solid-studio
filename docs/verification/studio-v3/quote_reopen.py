#!/usr/bin/env python3
"""Reopen the committed mixed-project copy and reconcile two quotes with measured slicer use."""
from decimal import Decimal, ROUND_HALF_UP
from hashlib import sha256
from pathlib import Path
import json
import struct


STEPS = [
    "until engine", "~600", "!btn_quote", "~350", "@saved-purchase",
    "!quote_next", "~350", "@saved-fdm-200", "!quote_5000", "~350", "@saved-fdm-5000",
    "!quote_next", "!quote_next", "!quote_next", "~350", "@saved-sla-5000",
    "!quote_reset", "~350", "@saved-sla-200", "!quote_5000", "~300",
    "key c=Escape wait=1", "~360", "!btn_quote", "~360", "@saved-return", "!quote_close",
    "~320", "key c=KeyS logo=1 wait=1", "until saved", "~300"
]


def require(ok, message):
    if not ok:
        raise ValueError(message)


def fingerprint(item):
    return sha256(json.dumps(item, sort_keys=True, separators=(",",":")).encode()).hexdigest()


def extract(document):
    revision = document["workspace_revision"]
    settings = revision["engineering"]
    return dict(revision=revision["revision"], batch=settings["batch_qty"],
                proofs=settings["print_proofs"], parts=settings["part_states"],
                purchase=fingerprint(settings["purchase_specs"]), selected=revision["selected_part"],
                source=revision["source_sha256"], signed=document["signed_off"], stale=document["delivery_stale"])


def rates(use, area):
    """Recalculate independently in decimal CNY, first by part and then by batch."""
    def cents(n):
        return n.quantize(Decimal(".01"),rounding=ROUND_HALF_UP)

    if use["method"] == "fdm":
        base = max(Decimal("3.50"), Decimal(str(use["material_cny"]))+Decimal(str(use["minutes"]))*Decimal(".24"))
    else:
        base = max(Decimal("12"), Decimal("10")+Decimal(str(use["resin_cm3"]))*Decimal(".78")
                   + Decimal(str(area))*Decimal(".06"))
    return {200:cents(cents(base)*Decimal(".94")), 5000:cents(cents(base)*Decimal(".74"))}


def check(record, folder, graph, snapshot, receipt):
    require(record["snapshot"] == snapshot and record["driver"] == sha256(Path(__file__).read_bytes()).hexdigest()
            and record["steps"] == STEPS and record["original_preserved"]
            and [key for kind,key in record["events"] if kind=="click"] ==
                [s[1:] for s in STEPS if s.startswith("!")], "Unexpected quotation replay")
    before = record["before"]
    settings = receipt["inputs"]["settings"]
    require(before["revision"] == receipt["revision"] and before["source"] == receipt["source_sha256"]
            and receipt["assembly_name"]=="mixed" and receipt["batch_qty"]==200
            and not receipt["all_validated"] and receipt["release_gates_passed"]==6
            and before["proofs"]==settings["print_proofs"] and before["parts"]==settings["part_states"]
            and before["purchase"]==fingerprint(settings["purchase_specs"]), "Changed mixed-project receipt")
    require(before == record["after"] and before["batch"] == 200 and before["selected"] == "part_006"
            and before["source"] == graph["loaded_source_sha256"] and not before["signed"] and before["stale"]
            and before["parts"] == [[f"part_{i:03}",k,"Committed"] for i,k in enumerate(
                ["Fdm","Mold","Cnc","Sla","SlsMjf","StandardHardware"],1)] and
            before["proofs"].keys()=={"part_001","part_004"}, "Quote trial changed manufacturing state")
    fields = {}
    screens = record["screens"]
    require(screens.keys() == {s[1:] for s in STEPS if s.startswith("@")}, "Missing proof comparison image")
    for name, screen in screens.items():
        path = folder/(name+".png")
        require(not path.is_symlink() and path.is_file(), "Missing comparison screen "+name)
        img = path.read_bytes()
        require(img.startswith(b"\x89PNG\r\n\x1a\n") and struct.unpack_from(">II",img,16)==(1440,900)
                and sha256(img).hexdigest()==screen["sha256"], "Wrong screen "+name)
        fields[name] = {key:row["label"] for key,row in screen["controls"].items()}
    require(fields["saved-purchase"] == fields["saved-return"] and
            fields["saved-purchase"]["lbl_quote_basis"] == "外购件试算" and
            fields["saved-purchase"]["lbl_quote_title"].endswith("part_006") and
            fields["saved-purchase"]["quote_quantity"] == "200", "Trial leaked into the next quote")
    summary = {}
    for part, method, note in [("part_001","fdm","按已确认切片"),("part_004","sla","按已确认分层")]:
        proof = before["proofs"][part]
        use = proof["usage"]
        require(use["method"]==method and proof["layers"]>0 and len(proof["sha256"])==64, "Absent print proof")
        node, = [p for p in graph["parts"] if p["part_id"]==part]
        area = node["metrics"]["surface_area_cm2"]
        quotes = []
        for n,rate in rates(use,area).items():
            name = f"saved-{method}-{n}"
            panel = fields[name]
            prefix = "q_"+method+"_"
            require(panel["lbl_quote_title"].endswith(part) and note in panel["lbl_quote_note"]
                    and panel["quote_quantity"]==str(n) and panel[prefix+"unit"]==f"{rate:,.2f}"
                    and panel[prefix+"lot"]==f"{n*rate:,.2f}" and panel[prefix+"delta"]=="0.00",
                    "Quote does not reproduce usage for "+name)
            quotes.append(dict(qty=n,unit=float(rate),src="quotations/"+name+".png"))
        unit, = [u for u in receipt["units"] if u["part_ids"]==[part]]
        require(unit["unit_cost_cny"]==quotes[0]["unit"] and unit["process"]==method,
                "Committed unit price differs from the original bill of materials")
        summary[part] = dict(usage=use, layers=proof["layers"], area_cm2=area, quotes=quotes)
    return summary


def capture(walk_log, output):
    import tempfile
    import mcp_audit
    import quote_audit
    import regression_audit as desktop
    from review_evidence import digest, fingerprint as tested, tested_sources, read

    original = mcp_audit.session(walk_log)/"projects/mixed.solidproj"
    hashes = desktop.tree(original)
    before = extract(read(original/"project.json"))
    output.mkdir()
    with tempfile.TemporaryDirectory(prefix="solid-reprice-") as tmp:
        ws, frames, log = desktop.capture(Path(tmp).resolve(),["--load",str(original)],STEPS)
        after = extract(read(ws/"projects/mixed.solidproj/project.json"))
        current, = ws.glob("out/v2_cache/engine/*/*/assembly_graph.json")
        events, = read(frames/"interactions.json")
        record = dict(before=before, after=after, original_preserved=desktop.tree(original)==hashes,
                      snapshot=tested(tested_sources([log])), driver=digest(Path(__file__)),
                      steps=STEPS, events=events["events"],
                      screens=desktop.capture_screens(frames,STEPS,output,quote_audit.FIELDS))
        desktop.record(output/"repriced.json",record)
        manifest, = (original/"04_ship").glob("*/*/manifest.json")
        summary = check(record, output, read(current), record["snapshot"], read(manifest))
        for part,result in summary.items():
            print(part,result["usage"],result["quotes"])


if __name__ == "__main__":
    import argparse
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("walk_log",type=Path)
    parser.add_argument("output",type=Path)
    args=parser.parse_args()
    capture(args.walk_log,args.output)
