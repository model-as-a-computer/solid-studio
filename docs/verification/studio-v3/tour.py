"""Choose one actual desktop frame per task and link it to the full session."""

import html
import json
from pathlib import Path
import re


# Every marker must match exactly one frame in the named scenario.
STOPS = {
    "hub": ("236", "Start at the project Hub. Open the sample, save a copy and find a seventh project on the second page. Search accepts its folder name too."),
    "intake": ("298", "Confirm the input scale for STL, then page through all 40 separate bodies. Replacing a file at the same path must change the displayed revision."),
    "folder": ("441", "Load an STL folder using centimetres, save it and reopen the 5,000-unit branch. Both bodies retain the original physical scale."),
    "references": ("404", "Inspect workbook quantities and the linked STEP evidence. Detach and undo a reference, then reopen it from the saved project."),
    "association": ("98", "Compare the selected STEP body with the mesh. Reject the unrelated solid before using the matching body for cavity work."),
    "files": ("366", "Open a named snapshot, restore it and try undo and redo. Save a separate branch, then return to the original project."),
    "quit": ("113", "Edit the batch and request an exit. The first prompt allows cancellation. The second tests discarding the unsaved edit."),
    "reconnect": ("378", "Disconnect the engineering worker. Retry after restoring it and check that the saved quantity matches the active document."),
    "migration": ("421", "Resolve conflicting fields before saving a legacy robot project into a new branch. Keep the original for comparison."),
    "goals": ("468", "Read the project intent in both languages. Confirm the allowed processes and protected part, then undo and restore the choice."),
    "camera": ("510", "Use the view cube and orthographic projection. Pick through the bore, change sides and check that reopening restores the camera."),
    "inspection": ("486", "Focus on the selected component, inspect a section and return to the assembly. Compare manual focus with following an engineering review."),
    "section": ("506", "Check the three section axes and move the cut plane. The restored project shows the saved X position."),
    "surface": ("483", "Choose a face, place an annotation and inspect spatial constraints. The stage shortcuts retain the same selected region."),
    "annotation": ("344", "Review the allowance and the protected interface. Reopen the part to see the note and edited feature at their saved locations."),
    "document": ("09b", "Protect a feature and assign manufacturing routes. Check the branch drawings and verify that the protected region survives the geometry edit."),
    "prompts": ("275", "Try a negation and a question before asking for a change. Inspect the proposed action, decline or accept it, then undo the result."),
    "compact": ("444", "Compare both side panels with the expanded viewport. Resize across the layout thresholds and inspect the engineering controls and chart."),
    "rows": ("261", "Page through units, filter the members and change their ranking. The selection follows component identity when a row changes position."),
    "group": ("105", "Lock a group, undo and redo the operation, then choose a shared powder route. Check the same membership after Save As."),
    "trade": ("28", "Compare the lower-cost option with the stiffness plan. Check the load and target budget before applying the proposed mix."),
    "explore": ("330a", "Vary the load and review material and budget constraints. The purchase candidate and the feasible manufacturing mix are separate decisions."),
    "oversize": ("72", "A 270 mm peer blocks the group on the filament and resin beds. Unlocking the 200 mm part restores the options it can use independently."),
    "oversized": ("630", "Retry a 300 mm part on the 256 mm filament bed. The warning must retain both dimensions after the second attempt."),
    "stages": ("218", "Change the active manufacturing process. Compare the mold overlay, cutter setup, resin stack, powder tray and layer playback."),
    "mold": ("46a", "Compare four gate layouts, move one gate and inspect flow fronts and pressure. Switch the cooling layout and check the sink warning."),
    "study": ("388", "Play the archived M02 temperature and pressure fields. Compare the topology report and incoming references before relying on the estimate."),
    "gate_chat": ("523", "Preview a proposed gate move and inspect the selected face. Undo and redo it, then review weld lines, vents and estimated price."),
    "morph": ("94", "Compare the original part with its shell and opening. Measure the draft and fillet on the edited geometry before reviewing the revised cavity."),
    "milling": ("570", "Compare three-axis and five-axis access. Preserve the corner first, then choose a radius and inspect its feature and setup sheet."),
    "milling_bores": ("573", "Inspect each bore separately. Different approach directions can change which faces the cutter and holder reach."),
    "milling_holder": ("579", "Look at the deep bore. A cutter can reach a surface while the holder collides. The machine setup stays in review."),
    "load": ("208", "Select distinct fixture and load faces, rotate the beam and change its thickness to 5.4 mm. A later input change withdraws the local pass."),
    "fit": ("39", "Compare the nominal and manufactured surfaces, apply the measured adjustment and verify undo, redo and save."),
    "overlap": ("25", "Review a package with overlapping geometry. The interface and motion evidence shows why this assembly cannot be issued."),
    "motion_clip": ("346", "Step through insertion and withdrawal. Compare the modeled force curve with the interference visible on the rigid path."),
    "motion_joint": ("352", "Sweep the hinge through intermediate angles. The contact check catches an obstruction between the endpoint poses."),
    "tabs_fdm": ("tabs-fdm-limit", "Inspect the filament wall limit. Change the sizing controls, inspect the datum and compare the trial and fit views before saving."),
    "tabs_mold": ("tabs-mold-edit", "Review a molded wall edit and the reference shape. Follow the selected member into datum, fit and delivery review."),
    "tabs_cnc": ("tabs-cnc-datum", "Check the machining wall and datum choices. Confirm that the fit review still refers to the selected CNC component."),
    "tabs_sla": ("tabs-sla-reference", "Compare the resin wall proposal with the source, then switch between datum, fit and delivery without changing members."),
    "tabs_sls": ("tabs-sls-fit", "Review a powder part through wall, datum and fit, then inspect the saved process choice."),
    "presets": ("65", "Compare quick and fine filament presets and inspect the nozzle setting. Check the chosen profile again inside the exported plate."),
    "fdm": ("529", "Follow the compensated bore from verified filament paths to a 60-layer virtual job. Pause, inspect the guide, resume and stop the simulation."),
    "wrist": ("628a", "Section the blocked wrist, then switch to a closed finger. Stop a preview and check the fine layer height using the actual extrusion Z coordinate."),
    "resin": ("75", "Read the highest-area layer and inspect drainage. Compare the tilted and flat poses and switch between laser hatches and mask exposure."),
    "powder": ("54", "Choose PA12 and glass-filled powder on separate members. Review tray placement and the refusal to lock members with incompatible grades."),
    "sealed": ("60", "A sealed cavity traps powder. Inspect the tray and confirm that neither confirmation control changes the saved decision."),
    "guide": ("600", "Start at the guide base, check the common origin and select sibling members. Compare their assembly sequence with the generated PDF."),
    "mixed": ("201b", "Trace five manufacturing routes and one purchased component. Confirm the purchase specification, then read the BOM and the remaining G4 and G5 failures."),
    "robot": ("173", "Inspect Adora Nano at assembly and component level. Only four of its 28 visual members passed the solid check. The package remains a draft."),
    "mechanical": ("612", "Compare the bracket before and after the 0.05 mm offsets. The estimated fit count improved, but drift and one structural check still block release."),
    "electronics": ("617", "Compare the enclosure before and after the 0.12 mm interface adjustment. The remaining snap-fit and drift checks keep the package in review."),
}


def notes(docs):
    """Render the numbered section of the local repair record, retaining source links."""
    def inline(text):
        def token(match):
            code, label, url = match.groups()
            if code:
                return f"<code>{code}</code>"
            if not re.fullmatch(r"(?:\.\./)*[\w./-]+(?:#[\w/-]+)?", url):
                raise ValueError(f"Expected an internal source or evidence link, got {url}")
            return f'<a href="{url}">{label}</a>'
        return re.sub(r"`([^`]+)`|\[([^\]\n]+)\]\(([^)\n]+)\)", token, html.escape(text))

    text = (docs / "REPAIRS.md").read_text().split("\n## Interpretation", 1)[0]
    sections = re.split(r"^### (\d+)\. (.+)\n", text, flags=re.MULTILINE)[1:]
    if sections[::3] != list(map(str, range(1, 23))):
        raise ValueError("Expected 22 ordered review findings")
    for n, title, body in zip(sections[::3], sections[1::3], sections[2::3]):
        yield (f'<details id="review-{n}"><summary><b>{int(n):02}</b> {html.escape(title)}</summary>'
               f'<div><a class="permalink" href="#review-{n}">Link to finding {n}</a>')
        for para in body.strip().split("\n\n"):
            if para.startswith("- "):
                yield "<ul>" + "".join(f"<li>{inline(row[2:])}</li>" for row in para.splitlines()) + "</ul>"
            else:
                yield f"<p>{inline(para)}</p>"
        yield "</div></details>"


def render(out: Path, runs, summary, gate_records, docs: Path):
    index = {run["key"]: run for run in runs}
    if index.keys() != STOPS.keys() or len(index) != len(runs):
        raise ValueError("Each walkthrough scenario must have one guide entry")
    stops = []
    for key, (marker, caption) in STOPS.items():
        run = index[key]
        frames = list(run["frames"])
        chosen = [i for i, name in enumerate(frames, 1) if name == marker + ".png" or name.startswith(marker + "-")]
        if len(chosen) != 1 or run["id"] != "run-" + key:
            raise ValueError(f"Check the selected frame and destination for {key}")
        stops.append(dict(key=key, title=run["title"], group=run["group"], caption=caption,
                          frame=chosen[0], frames=frames, events=run["events"]))
    gates = [{k: row[k] for k in ("assembly", "revision", "receipt", "screen", "files", "passed", "gates")}
             for row in gate_records]
    data = dict(stops=stops, gates=gates, stats=summary["stats"], extra=summary["supplementary"])
    raw = json.dumps(data, ensure_ascii=False, allow_nan=False, separators=(",", ":")).replace("<", r"\u003c")
    template = (docs / "tour_template.html").read_text()
    if template.count("/*TOUR*/") != 1 or template.count("<!--NOTES-->") != 1:
        raise ValueError("Check guide template markers")
    (out / "index.html").write_text(template.replace("<!--NOTES-->", "\n".join(notes(docs))).replace("/*TOUR*/", raw))
