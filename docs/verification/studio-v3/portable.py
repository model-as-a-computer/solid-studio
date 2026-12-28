"""Export the checked Chinese process comparison and selected desktop frames as one offline page."""
import argparse
from base64 import b64encode
from hashlib import sha256
import json
from pathlib import Path


DATA = '<script type="application/json" id="data">'


def inline(page, samples, prices, frame):
    """Share the report's own controls, chapter choices, prices and meshes verbatim."""
    head, block = page.split(DATA)
    text, end = block.split("</script>", 1)
    data = json.loads(text)
    selected = [*data["gallery"].values(), *data["priceShots"].values(), *data["cases"].values(), *data["walk"]]
    selected.extend(t["desktop"] for design in data["designs"] for t in design["trials"]
                    if t["study"]["batch_qty"] == 200)
    selected.extend(m["desktop"] for group in data["assemblies"] for m in group["members"])
    selected.extend(quote for group in data["assemblies"] for m in group["members"]
                    for quote in m.get("reopened",{}).get("quotes",[]))
    if "portable" in data or not selected or head.count("img-src 'self' file:") != 1:
        raise ValueError("Expected an unpacked Solid Studio report")

    def url(kind, content):
        return "data:" + kind + ";base64," + b64encode(content).decode("ascii")

    paths = sorted({item["src"] for item in selected})
    data["portable"] = {
        "images": {p: url("image/png", frame(p)) for p in paths},
        "samples": url("application/zip", samples),
        "prices": url("text/csv", prices),
    }
    text = json.dumps(data, ensure_ascii=False, allow_nan=False, separators=(",", ":")).replace("<", r"\u003c")
    head = head.replace("img-src 'self' file:", "img-src data:")
    return (head + DATA + text + "</script>" + end).encode("utf-8")


def create(root):
    index = json.loads((root / "checksums.json").read_bytes())

    def checked(name):
        path = root / name
        if path.is_symlink() or not path.is_file():
            raise ValueError("Missing or linked report input " + name)
        content = path.read_bytes()
        if sha256(content).hexdigest() != index[name]:
            raise ValueError("Changed report input " + name)
        return content

    frames = {"frames/"+name:row["sha256"] for name,row in json.loads(checked("captures.json")).items()}
    launches = json.loads(checked("quotations.json"))["launches"]
    frames.update({"quotations/"+key+".png":rec["sha256"]
                   for run in launches.values() for key,rec in run["screens"].items()})
    reopened = json.loads(checked("repriced.json"))
    frames.update({"quotations/"+key+".png":rec["sha256"] for key,rec in reopened["screens"].items()})
    if (root / "frames").is_symlink() or (root / "quotations").is_symlink():
        raise ValueError("Linked image folder")

    def frame(src):
        name = Path(src).name
        if src not in ("frames/"+name, "quotations/"+name) or not name.endswith(".png") or src not in frames:
            raise ValueError("Unrecorded frame " + src)
        index[src] = frames[src]
        return checked(src)

    return inline(checked("processes.html").decode("utf-8"), checked("process-samples.zip"),
                  checked("process-members.csv"), frame)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="New .html file outside the evidence directory")
    args = parser.parse_args()
    root = Path(__file__).resolve().parent
    dest = args.output.expanduser()
    if dest.suffix.lower() != ".html" or dest.resolve().is_relative_to(root):
        parser.error("Choose a new .html file outside the evidence directory")
    result = create(root)
    with dest.open("xb") as output:
        output.write(result)
    print(f"{sha256(result).hexdigest()}  {dest} ({len(result):,} bytes)")


if __name__ == "__main__":
    main()
