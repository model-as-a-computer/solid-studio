# 5 · Ship, manufacturing files and virtual printers

[Walkthrough](walkthrough.html#332) · [All ADRs](README.md) · [Engineering](04-engineering.md) · [Inputs and layout](06-inputs.md)

**Release verdict for ADR-08/14/24 — blocked.** I captured the live screens, waited for the slower process to finish, and checked the resulting files and queue. The [artifact inventory](artifacts.json) contains sizes, hashes, intermediate revisions and selected file contents. The [engine record](engine-events.json) contains the requests and responses. All jobs stayed in virtual mode. No physical machine, vendor or network printer was used.

## What Ship shows

Enter Ship from the robot's datum station [332](frames/332.png). Package generation starts automatically [333](frames/333.png). Select molding [334](frames/334.png), CNC [335](frames/335.png), SLS [336](frames/336.png), FDM [337](frames/337.png), SLA [338](frames/338.png) and purchased [339](frames/339.png). The drawing updates and the paper view is legible at the default window size. A4 [340](frames/340.png), BOM [341](frames/341.png) and the combined drawing [342](frames/342.png) are selectable. The lower return button restores Import [354](frames/354.png).

**P1 · A drawing can belong to a different part.** SLA shows **zero** items but opens `head_mount`. Purchased shows four and opens `base_link` with a molding drawing number. [state.rs:1516](../../../studio/src/state.rs#L1516) takes the process from the advisor, searches the actual graph, excludes tiny hardware, and falls back to the active part. [v3_engine.rs:1092](../../../studio/src/v3_engine.rs#L1092) selects the first assembly datum of each kind, or an estimated diameter. It does not require a datum on the drawn component. Empty groups should have no drawing. The selected part, drawing, quantity, material and indexed production file must agree.

**P1 · A4 on screen differs from the PDF.** Studio renders up to four template steps [drawing_view.rs:619](../../../studio/src/drawing_view.rs#L619) [v3_engine.rs:1130](../../../studio/src/v3_engine.rs#L1130). The mechanical guide [441](frames/441.png) still specifies M3 inserts and a snap assembly. The actual robot PDF has one A4 page, five text steps, abbreviated part lists and “4×” details including `wheel_2 vs wheel_2` and `head_mount vs head_mount`. Its exploded page uses a bounding projection. The [generator](../../../engine/crates/solid-deliver/src/iso_drawing_pdf.rs#L959) produces generic detail panels and [truncates steps](../../../engine/crates/solid-deliver/src/iso_drawing_pdf.rs#L1095). It does not show a verified order and magnified joint inspection for each operation. The robot requirement is a 14-step guide. Other designs need a sequence appropriate to their actual joints.

## P0 · A formal release can fail engineering validation

| Test | User-facing state | Disk and engine evidence |
|---|---|---|
| Robot draft [343](frames/343.png) [350](frames/350.png) | 25/28, 15 files, 31.24 MB, verified draft | A283 completed after 541.647 s. 118 files, 3,659,628,460 bytes. Engine indexed 110. G7 failed, 28 pending, 7/8. |
| Robot Confirm All [351](frames/351.png), Export [352](frames/352.png) and wait for completion [353](frames/353.png) | **28/28, 8/8, 99.9% yield, formal package verified** | A287 completed after another 503.564 s. 118 files, 3,659,628,461 bytes. **`all_validated=false`, 7/8, 28 pending, 99.1% yield.** The same nine files failed both times. |
| Drone [412](frames/412.png) [415](frames/415.png) [416](frames/416.png) | One interference, draft only, 11 files and 50.61 MB | B12 already gave 8/8 and 100% yield with three pending parts. Disk had 21 files, 131,198,649 bytes. The engine indexed 12. |
| Drone Confirm All [418](frames/418.png) [419](frames/419.png), Undo [420](frames/420.png), confirm and re-export [421](frames/421.png) [422](frames/422.png) | Warning clears, 8/8 and formal verified | B14 still reports three pending. **All 21 paths and SHA-256 hashes match the draft.** No fit or yield rerun was requested at confirmation. |
| Missing URDF component [467](frames/467.png) [468](frames/468.png) [469](frames/469.png) [470](frames/470.png) | 1/1, 8/8 and 11 files verified | B54–58 rejected load, fit, yield and **both** exports with `E_URDF_MISSING_MESH`. Studio's local worker still wrote a partial pack. |
| Deliberately unavailable output directory [495](frames/495.png) [496](frames/496.png) [497](frames/497.png) | Failure in the bottom status line, but still 8/8, green file counts, old verified receipt and “saved to” path | B84 returned a filesystem error. The virtual print attempt failed locally. Restoring the folder and retrying worked [498](frames/498.png). |

The robot failures were the STEP, STL and mesh cache for each of `base_link`, `screen_frame` and `screen_surface`. The 110 hashes that the engine did index matched the observed files in the completed draft. The gap covers the engine's verdict, omitted files and the revision being assessed.

The screen uses just two conditions in [state.rs:1862](../../../studio/src/state.rs#L1862) — all parts committed and no uncompensated clash. [state.rs:1896](../../../studio/src/state.rs#L1896) sets every part to committed and **sets compensation to true**. This makes the checks pass without measurement. [state.rs:3602](../../../studio/src/state.rs#L3602) verifies positive counts and an existing directory. [state.rs:4358](../../../studio/src/state.rs#L4358) has no consumer for `export_process_deliverables` results. A failed response is dropped. Preserve human approval as a separate event. It cannot resolve a failed solver, a missing component or a rejected file.

### What the engine gates actually test

The [server-side checks](../../../engine/crates/solid-deliver/src/process_deliverables.rs#L914) differ from both the UI and the gate names. The UI sent `assembly_path` on every observed process export.

| Gate | Actual condition | Missing acceptance evidence |
|---|---|---|
| G1 · BOM closes | At least one row | Every part included once and quote totals reconciled |
| G2 · Committed | Outside active session **or** zero pending | The source-path branch can pass with every part pending |
| G3 · Datum locks | Zero deleted-part residues | Locks exist when applicable and match final geometry |
| G4 · Yield | Post-fix yield gate | A verified fix on this revision and successful motion, drift and datum checks |
| G5 · No fake NC | No `.nc` in the engine list | None in the actual handoff. Two exist in the robot folder. |
| G6 · A4 | PDF prefix and more than 4,096 bytes | Correct steps, complete part list, readable pages and actual joint closeups |
| G7 · Deliverables | Every indexed item has its own validated flag | Required files are present, readable, manufacturable and from this revision |
| G8 · Fully indexed | Set of indexed paths is nonempty | Exact inventory equality, except a declared manifest, with sizes and checksums |

## P0 · Two independent writers publish to the same directory

[state.rs:3564](../../../studio/src/state.rs#L3564) starts the local worker and sends an engine request to the same directory. The engine [reloads the original assembly](../../../engine/crates/solid-deliver/src/process_deliverables.rs#L116). Its [dispatcher](../../../engine/crates/solid-cli/src/mcp.rs#L2430) reads `unit_overrides`, but Studio sends a `revision` string that the handler does not use. The local writer saves both manifest names [fab_beads.rs:1269](../../../studio/src/fab_beads.rs#L1269). Their final content depends on which export finishes last.

- **Robot.** The UI BOM [341](frames/341.png) is 6 mold, 2 CNC, 15 SLS, 1 FDM, 0 SLA and 4 purchased. The engineering graph [356](frames/356.png) has 6, 2, 10, 4, 2 and 4. The final procurement CSV has **4 mold, 2 SLS and 22 FDM**. At 200 its unit prices total ¥6,055.21, versus ¥9,888 in Studio. At the early snapshot [343](frames/343.png), 28 files already occupied 615,903,868 bytes. The final robot manifest was engine schema 3.0. The parallel `units_manifest.json` was still 2.4.
- **Mechanical.** Studio approved all three as SLS [439](frames/439.png) [442](frames/442.png) [444](frames/444.png). Its unit manifest cites `06_sls/pa12_gf_nesting.json`. That path is absent. The final BOM lists three FDM parts and the 25-file folder has three FDM machine archives. No SLS archive was delivered here.
- **Electronics.** Confirm and issue [550](frames/550.png) [551](frames/551.png) [552](frames/552.png). File observation during that export captured the local four-part CSV at 0 ms, the engine CSV at +11 ms, **schema 3.0 at +625 ms and schema 2.4 at +3,717 ms**. The engine version reported 16 files, 8/8 and four pending. The final local manifest reports 11 files. The folder contains 26. The local CSV assigns molding, molding, SLS and FDM. Its own locked second group is split. The final engine CSV assigns one SLS and three FDM. See the `551` write history.

**P0 · An older batch can be certified as current.** On the supplied STEP, commit CNC [579](frames/579.png). I first confirmed a completed 1,000-unit export [585](frames/585.png). Start another export, return to Allocate, change to 5,000 [586](frames/586.png) and wait there until completion [587](frames/587.png). Reopen Ship [588](frames/588.png) [589](frames/589.png). The screen shows 5,000, 8/8 and verified. Both manifests contain 1,000. B137 is still a 1,000-unit request. No 5,000-unit request followed. [state.rs:3644](../../../studio/src/state.rs#L3644) records the fingerprint at completion. It must compare the fingerprint captured at dispatch with the current revision and quarantine stale responses.

**P0 · Two unrelated models can replace one another.** Open `rev1/part.stl` [479](frames/479.png), generate and approve its pack [485](frames/485.png), then close and load `rev2/part.stl` [492](frames/492.png). Dimensions correctly change from 30 × 20 × 2 [480](frames/480.png) to 18 × 44 × 18 mm [493](frames/493.png). Cmd+E [494](frames/494.png) successfully opens Ship and writes to the **same** `out/deliverables/part_stl` directory. The old plate was replaced by a 90-layer job. [state.rs:1387](../../../studio/src/state.rs#L1387) keys loose-file output by assembly name. Use a source identity and immutable release revision. Keep the last good package until its successor passes validation.

## P0 · Process settings and output geometry diverge

| Process | What I checked |
|---|---|
| Molding | Ship generates only the first mold target with fixed parameters [fab_beads.rs:1081](../../../studio/src/fab_beads.rs#L1081). For the four-solid STEP I separately committed the **21.85 cm³ tray** [562](frames/562.png) [564](frames/564.png) and **10.22 cm³ lid** [565](frames/565.png) [567](frames/567.png) [569](frames/569.png). Each resulting STEP reopened as **four solids, 42.7774 cm³**. Both STL derivatives have identical SHA-256 starting `48ef2074e3e09dc4`. The shipped tray file also contains all four solids. B119 and B123 report zero faces drafted and one edge filleted. [cad_loader.rs:1799](../../../studio/src/cad_loader.rs#L1799) assigns the original STEP to each child. [cad_loader.rs:1977](../../../studio/src/cad_loader.rs#L1977) passes the entire source for editing. Preserve a subshape identity through edit and export. |
| CNC | Studio wrote roughing `.nc` and a setup sheet [fab_beads.rs:638](../../../studio/src/fab_beads.rs#L638) [fab_beads.rs:1094](../../../studio/src/fab_beads.rs#L1094), including files for fallback parts. There was no matching CNC ISO PDF in these UI packages. The single STEP was committed CNC [579](frames/579.png). B136 still procured it as a molded item. |
| SLS | The robot archive contains two objects. It is titled PA12-GF but its `Metadata/print_profile.json` specifies **Bambu Lab X1C / P1S, PET-CF, 35% gyroid**. The [3MF writer](../../../engine/crates/solid-deliver/src/threemf.rs#L380) supplies those settings. The [checklist](../../../engine/crates/solid-deliver/src/process_deliverables.rs#L848) prints a pass for every listed item without a per-cavity escape result. |
| FDM | Choose PLA+ and F-C, inspect 0.16 mm and 12 layers [487](frames/487.png), commit [489](frames/489.png), return [490](frames/490.png) and explicitly re-export [491](frames/491.png). Inside the actual `.gcode.3mf`, `Metadata/plate_1.gcode` matches the loose G-code byte for byte and specifies **PETG, 0.20 mm, 0.4 mm nozzle, 10 layers, 20% gyroid, zero XY hole compensation**. The earlier F-B preview was seven layers [481](frames/481.png) [482](frames/482.png). The same plate survived both choices. `8/8` persisted through the parameter edit [488](frames/488.png). |
| SLA | Studio supplied supported STLs and an exposure spec, including one for a fallback part when there were zero SLA selections. There was no `.ctb` or `.sl1s` in the observed Studio packs. The direct control below checks that this capability does exist separately. |
| Purchased | The UI, procurement CSV and unit summaries disagree about the number and identity of standard items. The purchased drawing can show the molded base. A supplier should receive quantities and exact identifiers linked to BOM lines. |

[fab_beads.rs:987](../../../studio/src/fab_beads.rs#L987) limits local FDM, CNC and SLA targets to 2, 3 and 2. Empty process lists receive the first non-hardware part. [fab_beads.rs:1210](../../../studio/src/fab_beads.rs#L1210) checks category counts, byte thresholds and presence of a primary path. This explains the extra files, including an NC program in a nominally all-SLS release. Use one canonical process assignment, render previews from the files being issued and validate the complete directory in a new staging location before atomic publication.


**Additional measured failure.** A 200 mm part produced local and engine toolpaths with X spans of 109.58 and 199.58 mm in the same folder. A same-name part also reused an older job until the cache was cleared. [The scale and cache tests](07-startup.md) include controls and an independent reader. A third rejected virtual job is visible at [E16b](frames/E16b.png).

## Separate diagnostic · What the same engine can produce

I ran [control.py](control.py) against the **unmodified** release helper, in a separate workspace, using the same mechanical STL. These checks are independent of the Studio walkthrough. Supplying the engine's own bore-part ID and 9.81 N made the sizing call succeed. The Studio-style ID failed. The explicit process map exercised file writers that the ordinary Studio export did not select.

- Assign all three to SLS. The engine produced a three-object archive with all 536 triangles. It still labeled the procurement row FDM. The mixed control also retained that same FDM row, despite assigning the bearing block to CNC, the cover to SLA and the arm to SLS. The [override path](../../../engine/crates/solid-deliver/src/process_deliverables.rs#L132) changes part assignments but a part-level override does not update the unit process used by [the BOM](../../../engine/crates/solid-deliver/src/process_deliverables.rs#L1011).
- The **mixed** control returned 8/8, zero pending and `all_validated=true`. Its CNC PDF correctly includes Ø22.00 H7. The CNC STEP was marked validated, yet the supplied OCCT inspector returned **`brep_valid=false`**, one solid and 512 faces. The [validator](../../../engine/crates/solid-deliver/src/process_deliverables.rs#L499) writes a faceted STEP and tests `is_file()`. An independent round trip and geometric validity check must be mandatory.
- The same run emitted an SLA `.ctb`. Reading the writer's own [header layout](../../../engine/crates/solid-deliver/src/iso_drawing_pdf.rs#L1120) gave **115 × 100 cells, 96 layer records**. The exposure specification reports **783 layers** at 0.05 mm. The manifest calls it 8K after a [112-byte minimum](../../../engine/crates/solid-deliver/src/process_deliverables.rs#L643). The payload writer uses area and role for each rectangle without recording its position. I could not establish slicer or machine interoperability. A format-specific decoder must reproduce the exact layer masks and the exposure specification before release.

### The missing 65th tool

The actual handshake advertises 65 tools including all seven ADR-24 additions. Replaying [octos_bridge.rs:296](../../../studio/src/octos_bridge.rs#L296)'s 180-byte look-ahead against the recorded response recognized **64**, excluding only the last entry, `drawing_export_iso_2d_pdf`. [octos_bridge.rs:395](../../../studio/src/octos_bridge.rs#L395) displays the larger schema count. Confirm All attempts the call [state.rs:1903](../../../studio/src/state.rs#L1903) but no such request was recorded. Parse the response structurally. Assert set equality and exercise the drawing action end to end. The successful PDF in the direct control came from the export pipeline.

## P0 · Virtual printer rejections become green acknowledgements

The selected profile, queue and reply differ. These were explicit clicks in an isolated **virtual** print bay. The UI labels the job as simulated. I found no physical dispatch in any trace.

| Sequence | Studio reports | What the helper and queue file contain |
|---|---|---|
| Robot, select each machine [344](frames/344.png) [345](frames/345.png) [346](frames/346.png), choose Form 4, queue [347](frames/347.png) [348](frames/348.png), wait [349](frames/349.png) [350](frames/350.png) | 18% while waiting and after acknowledgement, 420 layers, 76 minutes | A285, Bambu X1C, queued at 0%, 1,006 layers, 1,060.53 min |
| Drone draft, Form 4 [417](frames/417.png) | Accepted, validated, 420 layers, 76 min even with a clash | B13, Bambu X1C, queued at 0%, 283 layers, 90.49 min |
| Drone, UnionTech SLA [423](frames/423.png) | Accepted, validated, job 2 | B15, Bambu X1C, same 283 layers |
| Drone, Bambu [424](frames/424.png) [425](frames/425.png) | **Accepted, validated, job 3 at 18%** | B16, **`rejected_build_volume`**, 0%, 191 layers |
| Supplied STEP, Bambu [590](frames/590.png) | **Accepted and validated**, 142 layers | B138, **`rejected_build_volume`**, 0%, 84 layers |

1. [state.rs:1273](../../../studio/src/state.rs#L1273) can queue from a draft without invoking the release guard. [state.rs:1328](../../../studio/src/state.rs#L1328) replaces `jobs.json` with a single local object describing 18% progress before acknowledgement. The engine persists an array. In each of the three drone snapshots the array had **one** entry. The last two had the same job ID for different files.
2. [state.rs:1340](../../../studio/src/state.rs#L1340) sends `printer_id`, `plate_job_path` and `dry_run`. The [real handler](../../../engine/crates/solid-cli/src/mcp.rs#L2459) expects `printer_profile`, `mode` and optionally `endpoint_url`. With those absent, the profile defaults to Bambu and the mode defaults to virtual. The actual file path is passed. No endpoint was provided. The job response explicitly says `endpoint_reachable=false`.
3. [state.rs:4358](../../../studio/src/state.rs#L4358) looks for the exact quoted string `"rejected"`. A successful JSON-RPC envelope containing [`rejected_build_volume`](../../../engine/crates/solid-deliver/src/printer_dispatch.rs#L305) enters the accepted branch. The renderer retains local estimates. The displayed 18% is independent of actual progress.

**Required test.** Fail closed on pending, rejected, missing, stale or unknown results. Correlate the immutable package hash, revision, job ID, compatible profile and returned status. Use the engine as the single owner of queue history. With no physical equipment, test cancellation, retry, duplicate replies, a rejected volume and an out-of-order response on a virtual endpoint. Show a validated job only after the correct checks succeed.
