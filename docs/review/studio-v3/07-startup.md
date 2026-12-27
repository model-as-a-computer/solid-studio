# 7 · Startup, toolpath scale and stale geometry

[Walkthrough](walkthrough.html#D05) · [All ADRs](README.md) · [Ship](05-delivery.md) · [Method](method.md)

I ran **30 additional hidden app launches** after the 609-frame user journey. The [startup record](startup.json) covers 16 initial states and four paired repetitions. The [dimensions record](dimensions.json) covers ten launches for scale, cache reuse and the interactive control. The [case list](harness/startup-cases.json) exercises all 23 named startup options in [state.rs:4444](../../../studio/src/state.rs#L4444). The sequence still starts the shipped application with Makepad Remote. These examples test the specific combinations listed. They do not exhaust every alias or combination.

## P0 · A startup approval can precede engine initialization

All 16 launches completed `initialize` and `tools/list`. They advertised 65 tools. **Zero `tools/call` messages were sent.** That includes the optimizer, explicit fit repair, loading the CAD, export and virtual dispatch. I repeated four cases with an added UI action after the tool count appeared. The same helper then handled seven tool calls. Only the local work had run during the first pass.

| Startup route | Observed state |
|---|---|
| Default [D01](frames/D01.png), then missing input plus Ship [D02](frames/D02.png) | The first opens the Hub. The second shows a waiting state. No corresponding release was written. |
| Import with a section and 750 units [D03](frames/D03.png), then 75% peel, stress and 1.5 kg [D04](frames/D04.png) | The model opens. A non-preset batch is possible from the command line. The stress view updates before any engineering call. |
| Allocate with `--batch 5000 --optimize` [D05](frames/D05.png) | 5,000 in the summary, 200 in the plan cards and lower status. [state.rs:4568](../../../studio/src/state.rs#L4568) constructs a 200-unit prompt. Clicking the optimizer later [E05a](frames/E05a.png) [E05b](frames/E05b.png) issued an actual 200-unit call. |
| Adapt with a tiny part and group scope [D06](frames/D06.png), CNC three-axis [D07](frames/D07.png), SLA phase [D08](frames/D08.png), SLS [D09](frames/D09.png), PA66+GF30 with straight cooling [D10](frames/D10.png) | The stations open. The CNC screen still labels its mode five-axis. The cooling view displays 41.6 → 32.7 s and 0.75 mm with no cooling response. |
| Wall with 20 kg [D11](frames/D11.png), selected-part pin [D12](frames/D12.png) | The UI computes a local result and places the note. The startup pin always uses `[0.18, 0.28, 0.14]` [state.rs:4697](../../../studio/src/state.rs#L4697). It does not establish a measured face location. |
| Overlapping blocks with `--fix-fit` [D13](frames/D13.png) | The start state shows zero clashes, 99.9% yield and 1.4 mm clearance. When I switched to Wall, then Fit and Sweep [E13a](frames/E13a.png) [E13b](frames/E13b.png), the wall request failed because there was no active assembly. The fit request that supplied the source path identified one pre-fix clash. The engine sweep reported 0.15 mm. |
| Missing URDF visual with `--commit-all --export-units` [D14](frames/D14.png) | Formal pack, 8/8, 11 files. In the repeat [E14a](frames/E14a.png) [E14b](frames/E14b.png) the button sent the export after the handshake. The helper rejected the missing visual. The same formal receipt persisted. |
| 750-unit draft, BOM and virtual dispatch [D15](frames/D15.png) | A job appears at 18% for an unapproved part at 0/1. Its UI explicitly describes a local simulation. |
| 320 mm bar, dual view and virtual dispatch [D16](frames/D16.png) | A local job is marked printing at 18%. Clicking again [E16a](frames/E16a.png) [E16b](frames/E16b.png) sent the request. The engine returned `rejected_build_volume`, 0%, 57 layers. Studio displayed accepted, checked, 18%, 142 layers. This is a third independent false acknowledgement. |

[Studio initialization](../../../studio/src/state.rs#L286) starts the bridge and immediately interprets arguments at [state.rs:300](../../../studio/src/state.rs#L300). Only [octos_bridge.rs:195](../../../studio/src/octos_bridge.rs#L195) populates available tools when processing status events. The tests in [state.rs:2315](../../../studio/src/state.rs#L2315), [state.rs:3579](../../../studio/src/state.rs#L3579) and [state.rs:1340](../../../studio/src/state.rs#L1340) can therefore skip the load, export and dispatch. The remote wait [state.rs:4714](../../../studio/src/state.rs#L4714) covers local workers. Runtime readiness needs an explicit state and a queued or rejected request for each action. A completed local preview must remain visibly unvalidated until the matching engine result arrives.

## P0 · A preview scale reaches the production directory

I generated five simple boxes with identical 16 × 4 mm cross sections. Only their lengths differ. I opened each directly in Ship with confirmation and export enabled, then read its `02_fdm/*.gcode`. The product marked every pack 8/8. For these startup tests, the local writer can include FDM files even when it initially assigns the part to molding. The interactive case below explicitly selects FDM.

| Designed length | Frame | Local X span | Local Y span | Layer records |
|---:|---|---:|---:|---:|
| 140 mm | [F01](frames/F01.png) | 139.58 | 15.58 | 14 |
| 141 mm | [F02](frames/F02.png) | 109.58 | 12.062 | 11 |
| 200 mm | [F03](frames/F03.png) | 109.58 | 8.38 | 8 |
| 250 mm | [F04](frames/F04.png) | 109.37 | 6.41 | 6 |
| 251 mm | [F05](frames/F05.png) | 83.37 | 4.724 | 4 |

The [measurement script](harness/measure.py) measures the range of X/Y endpoints with positive extrusion within layers, excluding separately labeled skirt and custom sequences. These are centerline spans. The small difference from an exterior face is expected. Increasing the source by **1 mm** should never shorten the resulting path by **30 mm**. The startup output also includes negative X and Y coordinates. The engine's [own build check](../../../engine/crates/solid-deliver/src/printer_dispatch.rs#L249) requires nonnegative coordinates within a small allowance.

**Cause.** [fab_beads.rs:285](../../../studio/src/fab_beads.rs#L285) uses a preview scale of 110 / maximum dimension above 140 mm and 84 / maximum dimension above 250 mm. [fab_beads.rs:427](../../../studio/src/fab_beads.rs#L427) centers the preview paths around zero. [fab_beads.rs:559](../../../studio/src/fab_beads.rs#L559) rescales estimated volume and time. [fab_beads.rs:1037](../../../studio/src/fab_beads.rs#L1037) and [fab_beads.rs:1063](../../../studio/src/fab_beads.rs#L1063) write the preview segments to a manufacturing file, with no corresponding restoration of size or plate position. [fab_beads.rs:608](../../../studio/src/fab_beads.rs#L608) additionally adds a fixed 0.20 mm to each layer Z. The nominal 2 mm test from [F06](frames/F06.png) ends its extrusion at 2.20 mm.

### Positive control in the normal app

- I opened an identical 200 mm bar through the Hub [F08](frames/F08.png) and let the program create its draft [F09](frames/F09.png) and approved pack [F10](frames/F10.png). The final engine file measures 199.58 × 15.58 mm over 20 layers.
- I repeated the 200 mm test as a **new project** [G02](frames/G02.png), explicitly chose FDM [G03](frames/G03.png), committed it [G04](frames/G04.png) and entered Ship [G05](frames/G05.png). Studio's eight-layer preview still displayed the correct input dimensions of 200 × 16 × 4 mm.
- I monitored the same output file through the draft and explicit formal export [G06](frames/G06.png) [G07](frames/G07.png). In both, the local writer first published **109.58 × 8.38 mm, eight layers**. The engine replaced it after about **67 ms** and **62 ms** with **199.58 × 15.58 mm, 20 layers**. The final archive's embedded plate matched that later engine file. See `G.changes` in [dimensions.json](dimensions.json). The app exposed two different geometric scales at one pathname. The outcome depends on the final writer and the moment the file is read.

## P0 · Reusing a part name can issue the previous job

I launched the release with `rev1/part.stl` [F06](frames/F06.png) and then `rev2/part.stl` [F07](frames/F07.png) in the same isolated home, with no intervening FDM preview. Both formal exports reported success. The two source hashes and the two molding derivatives differ. Their FDM `.sbd` files and G-code are **byte-identical**. A third launch of rev2 in a fresh home [G01](frames/G01.png) restores the correct shape.

| File | Source dimensions (mm) | Produced XY span (mm) | Layers | G-code SHA-256 prefix |
|---|---|---|---:|---|
| F06, first | 30 × 20 × 2 | 29.58 × 19.58 | 10 | `3c359a7b4a3c57` |
| F07, second | 18 × 44 × 18 | 29.58 × 19.58 | 10 | `3c359a7b4a3c57` |
| G01, same second input, clean cache | 18 × 44 × 18 | 17.58 × 43.58 | 90 | `036dcbf83cd26a` |

The cached preview file is named only by sanitized part ID [fab_beads.rs:546](../../../studio/src/fab_beads.rs#L546). Delivery reads that path without proving which mesh, part transform or slice settings produced it [fab_beads.rs:1036](../../../studio/src/fab_beads.rs#L1036). This differs from the later interactive overwrite in [Ship](05-delivery.md), where previewing the second part and running the engine did replace the old toolpath. Include source digest, subshape, transformation, unit, settings, slicer and machine identity in every cache key. Restrict preview data to a dedicated cache. Reconstruct the final, full-size path bounds from the serialized file before any approval or dispatch.
