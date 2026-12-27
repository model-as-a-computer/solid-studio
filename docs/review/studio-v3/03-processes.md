# 3 · Walk all five process stations

[Walkthrough](walkthrough.html#137) · [All ADRs](README.md) · [Engineering checks](04-engineering.md) · [Delivery](05-delivery.md)

The tests followed one 65 × 30 × 24 mm finger through the process tabs, then the robot base through all four molding modes. The tabs preserve the active part. Different stations have genuine, distinct rendered scenes. A process animation, a generated mesh and a validated manufacturing file are three separate checks here.

## Selection and indivisible groups

Open Adapt, switch to the four-part group [138](frames/138.png), step to left finger b [139](frames/139.png), step back [140](frames/140.png), restore part view [141](frames/141.png). The counter and labels follow the selection. These work.

**P0 · The indivisible group can split (ADR-15/17).** Select CNC, switch to the locked four-part group [177](frames/177.png) and commit [178](frames/178.png). Import [179](frames/179.png) shows **FDM 3/4**, with right finger b still pending. The receipt confirms a CNC edit to left finger a. Undo [180](frames/180.png) restores 2/4. SLS commits reproduce the split [232](frames/232.png) [233](frames/233.png). The lock and group scope do not constrain [state.rs:3259](../../../studio/src/state.rs#L3259), which updates a single selected ID. It neither changes the unit process nor blocks the conflicting assignment. Resolve group membership before writes, validate the whole transaction and offer one undo for all affected parts.

## FDM extrusion

**Working.** For the finger, the viewport shows support, model, nozzle, ghost and path layers [142](frames/142.png). The first and fifth scrub positions step from 108 to 539 of 862 moves [143](frames/143.png) [144](frames/144.png). Playback crosses layer boundaries [145](frames/145.png) [146](frames/146.png). A vertical drag seeks to layer 21 [150](frames/150.png). Speed and flow coloring [151](frames/151.png) [152](frames/152.png) and individual outer wall, inner wall, infill, support, travel and ghost switches [153](frames/153.png) [154](frames/154.png) affect rendering. While paused, the arrows step from 32 to 33 and back [156](frames/156.png) [157](frames/157.png) [158](frames/158.png). With the ghost switch focused, Space both starts playback and disables the outline [159](frames/159.png). A second Space reverses both [160](frames/160.png). The two handlers need one consumer per key. Accessibility lint reported eight unnamed scrub buttons on the FDM page.

**P0 · Three different slice states can be displayed for one job (ADR-14/15).** Run all three presets, then compare the controls, worker result and actual viewport.

| Input | App and helper observations |
|---|---|
| F-B fast draft, 0.28 mm, 15% grid | Receipt requests 0.28 mm [161](frames/161.png). The local completion says **0.20 mm, 120 layers** [162](frames/162.png). The engine returned **0.28 mm, 86 layers**. Re-selecting the cached preset still shows 0.20 mm [175](frames/175.png). |
| F-C fine, 0.16 mm | The preview shows 380 layers [164](frames/164.png). The engine result also contains 380. Check effective orientation and scale when comparing presets. |
| F-A strength and nozzle selection | Strength uses PETG-CF [165](frames/165.png). Selecting **0.6 mm** is acknowledged, then the readout and nozzle tag both say **0.4 mm** [166](frames/166.png). The engine returned 0.6 mm. |
| Filament, infill and support | Switch PLA+ [167](frames/167.png), back to 0.4 mm and PETG-CF [169](frames/169.png), 20% grid [170](frames/170.png), supports off [171](frames/171.png), then supports on and 30% gyroid. The last settled view still read **20% grid** [173](frames/173.png). The worker and MCP paths run asynchronously. |

The local slicer [fab_beads.rs:285](../../../studio/src/fab_beads.rs#L285) changes scale above 140 mm, overrides nozzle and layer settings by size and facet count, and caps small-part previews at 0.4/0.20 mm. [state.rs:2677](../../../studio/src/state.rs#L2677) also has a cache path. The second request [state.rs:2700](../../../studio/src/state.rs#L2700) omits material and wall count. Its completion [state.rs:4380](../../../studio/src/state.rs#L4380) checks part identity without matching the process settings, and can replace the bead data while keeping fields from the earlier summary. Bind geometry content, material, orientation, requested and effective settings and generation to preview, estimate and export. Show explicit approval for any scale or parameter substitution.

A final pass on the finger exercised the remaining move segments [372](frames/372.png) [373](frames/373.png) [374](frames/374.png) [375](frames/375.png) [376](frames/376.png) [377](frames/377.png) [378](frames/378.png). They moved from 169/677 to 677/677. The hidden numeric buttons lack accessible names. The [issued plate](05-delivery.md) also demonstrates where the preview parameters are lost.

## CNC

The five-axis animation responds to fixture, rough, finish and chamfer phases [183](frames/183.png) [184](frames/184.png) [185](frames/185.png) [186](frames/186.png). The angles change on play and pause [187](frames/187.png) [188](frames/188.png). I exercised collision view [189](frames/189.png) and independently toggled the trunnion, billet, path, coolant and corner warnings [190](frames/190.png). The three-axis tab zeros the A/C readout [192](frames/192.png) but retains the “five-axis finishing” timeline label. The collision mode gives a visual warning. No `cnc_analyze_toolpath` call, numerical clearance or collision inspection report accompanied this sequence.

**P0 · Preserving corners still requests a 3 mm fillet.** Select each variant, commit, wait for the file receipt, then save both results before the next click.

| Variant | UI | Studio STL SHA-256 prefix | Engine STL SHA-256 prefix |
|---|---|---|---|
| C-A, five axes | [182](frames/182.png) [191](frames/191.png) | `fcdf841c66718da` | `a0f1ea5a06addb5` |
| C-B, three axes with R3 | [192](frames/192.png) [193](frames/193.png) | `fcdf841c66718da` | `a0f1ea5a06addb5` |
| C-C, two setups and sharp corners | [194](frames/194.png) [195](frames/195.png) | `fcdf841c66718da` | `a0f1ea5a06addb5` |

Both files are separately identical across the three choices. The two generators differ from each other. Each engine spec calls the process `mold`, records mesh smoothing at R3 and a null STEP path. [state.rs:3311](../../../studio/src/state.rs#L3311) selects R3 for every CNC variant and omits a process field. The live pricing choices ¥105, ¥64 and ¥78 have no corresponding geometry distinction. Check radius, machining setup and process metadata on independently re-read outputs. See [output checks](artifacts.json).

## Resin printing

The desktop MSLA and industrial laser views are distinct. MSLA provides four phases [198](frames/198.png) [199](frames/199.png) [200](frames/200.png) [201](frames/201.png), peak search [202](frames/202.png), keyboard navigation [203](frames/203.png) [204](frames/204.png), a hollow cutaway [205](frames/205.png), supports [206](frames/206.png) and six visibility switches [207](frames/207.png). The 35°, 45° and flat variants reached 646, 683 and 482 layers [197](frames/197.png) [208](frames/208.png) [209](frames/209.png). Dragging the vertical control moved to 362/482 [211](frames/211.png). Laser mode shows a move counter, recoating and scan phases [212](frames/212.png) [213](frames/213.png) [214](frames/214.png) [215](frames/215.png) [216](frames/216.png). Playback advances [217](frames/217.png), pauses [218](frames/218.png) and supports a cutaway [219](frames/219.png). I committed the SLA selection [220](frames/220.png) and switched back to MSLA [221](frames/221.png).

**P1 · Peak peel jumps to the advertised layer but reports a different measurement.** At layer 420 the button says 8.4 cm² and the selected layer says 1.7 cm² [202](frames/202.png). On flat-solid, the receipt for layer 131 says **10.5 cm² and 10.5 N**, while the same frame reads **2.0 cm² and 1.3 N** [210](frames/210.png). The peak comes from the slice stack [state.rs:2949](../../../studio/src/state.rs#L2949), while viewport-derived values are written through [viewport3d.rs:2195](../../../studio/src/viewport3d.rs#L2195) and [app.rs:3281](../../../studio/src/app.rs#L3281). Require the same indexed area, unit conversion and force model for the plot, label and peak action. The worker is a local preview. Neither an 8K exposure file nor a hardware-ready print follows from the on-screen “8K” label alone.

## SLS / MJF

Choose PA12-GF [222](frames/222.png), change to PA12 [223](frames/223.png), disable nesting [224](frames/224.png) and beam [225](frames/225.png), then re-enable them. The four phases [226](frames/226.png) [227](frames/227.png) [228](frames/228.png) [229](frames/229.png) and play/pause [230](frames/230.png) [231](frames/231.png) work. There are two separate commit buttons. After selecting each material and committing [232](frames/232.png) [235](frames/235.png), Import still showed ¥9,888 and the same locked FDM unit [233](frames/233.png) [236](frames/236.png).

**P1 · The station illustrates a powder bed but does not establish packing or material traceability.** The rendering draws two translated copies of the active part [viewport3d.rs:2727](../../../studio/src/viewport3d.rs#L2727). The selected grade changes a stage label [state.rs:1921](../../../studio/src/state.rs#L1921). The part commit stores only process and decision. A quote or dispatch needs the actual powder grade, member IDs, transforms, count and collision-free placement carried into the pack. A further discrepancy is the SLA footer labeled “return to allocation” [197](frames/197.png) whose handler opens SLS [app.rs:4592](../../../studio/src/app.rs#L4592). I verified the transition on the built-in test model [526](frames/526.png) [527](frames/527.png). The next click correctly opens Wall [528](frames/528.png).

## Injection molding

### Tool and material selection

The demolding station has M-A side actions [239](frames/239.png), M-B pass-through [245](frames/245.png) and M-C lifter [246](frames/246.png). Clamp, fill, pull and eject [240](frames/240.png) [241](frames/241.png) [242](frames/242.png) [243](frames/243.png), cavity, parting line, slider, ejector and draft layers [244](frames/244.png) respond. Under PC/ABS, the M-A estimate changed from ¥151k to ¥217k to ¥289k across 7075, P20 and 718H [280](frames/280.png) [281](frames/281.png) [282](frames/282.png). Selecting two cavities moved it to ¥405k [283](frames/283.png). I paged through **all 50** materials, checked wraparound [284](frames/284.png) [285](frames/285.png) [286](frames/286.png) and recorded distinct names, property summaries and prices in the [material table](materials.json). The injection picker includes an optical photosensitive resin at 50/50. Each entry needs a validated material card and an explicit process compatibility check.

### DFM morph

Turn off all four edits and the original-design overlay [248](frames/248.png). The left side correctly shows zero savings but the stage still claims +1.5° and R2.5. Apply, enable local shelling, apply again, enable pass-through and apply again. Finally turn on fillet and draft [254](frames/254.png) [255](frames/255.png) [256](frames/256.png) and apply all.

| Edits committed | Studio STL prefix | Engine STL prefix | Recorded operation |
|---|---|---|---|
| All off [249](frames/249.png) | `b71bafde95e4ad3` | `5460ffdff9dbfbd` | 0.55% scale compensation |
| Shell [251](frames/251.png) | Same | Same | Same |
| Shell and pass-through [253](frames/253.png) | Same | Same | Same |
| All four [257](frames/257.png) | `0a4c1545e96b8a7` | `82e53dc57015dcf` | Mesh draft, smoothing and scale |

**P0 · The side-action savings and shelling preview can be accepted without those edits in the output.** [state.rs:3294](../../../studio/src/state.rs#L3294) sends only draft, radius and shrinkage. [app.rs:4609](../../../studio/src/app.rs#L4609) forces pass-through on morph acceptance. Verify shell thickness, side opening connectivity and changed volume on the actual revision before showing savings or updating the quote. The changed all-on case is a positive control for the comparison.

### Fill, cooling and ejection

**P1 · Fill is an animation in this workflow (ADR-10/12/13).** Switch to fill [258](frames/258.png), click 17% and 100% [259](frames/259.png) [260](frames/260.png), then the filling phase and drag on the model [261](frames/261.png). The camera moves, the header stays at 72%, and the lower legend still describes demolding. [app.rs:2333](../../../studio/src/app.rs#L2333) hardcodes the percentage. The [viewport hit handling](../../../studio/src/viewport3d.rs#L5237) has no gate-drag path. No editable gate, clamp-force curve, four-candidate run, mesh-based result comparison or solver provenance appeared. Separate engine tools are advertised, but this UI session never invoked them.

**P0 · Passing indicators survive failed engineering calls (ADR-19).** Compare conformal and straight paths [262](frames/262.png) [263](frames/263.png). Cycle estimates changed from 50.1 to 63.5 seconds and warp from 1.04 to 1.85 mm. Inspect actual, 5× and compensated views [264](frames/264.png) [265](frames/265.png) [266](frames/266.png). Larger ejectors turn four warnings into “safe” [267](frames/267.png). Toggle the five overlays [268](frames/268.png), advance through fill, pack, cool and eject [269](frames/269.png) [270](frames/270.png) [271](frames/271.png) [272](frames/272.png), then apply conformal cooling [273](frames/273.png) [274](frames/274.png). The display reaches **0.35 mm and green**. ABS, PA66+GF30, PC and POM change temperature and ejector warnings [275](frames/275.png) [276](frames/276.png) [277](frames/277.png) [278](frames/278.png). All five shortcuts displayed 50.1 seconds and 0.35 mm in the compensated state.

During this sequence, including the material traversal, the first 61 calls each to `mold_simulate_packing_cooling` and `mold_verify_undercut_ejector` all failed to read `base_link.meshbin` as STL. [state.rs:3171](../../../studio/src/state.rs#L3171) sends that file. [model.rs:802](../../../studio/src/model.rs#L802) uses local cycle and warpage factors and [state.rs:3154](../../../studio/src/state.rs#L3154) selects compensation and commits. There was no `mold_simulate_warpage_fea` request. Keep the interactive estimate, expose the actual solver status and block validation until the required analyses have succeeded for the chosen geometry and material.

### ADR-13 · Separate native backend

The repository does contain [native solve and cache logic](../../../engine/crates/solid-moldflow/src/openfoam.rs#L623). The [external runner](../../../engine/crates/solid-moldflow/src/openfoam.rs#L686) requires a forced rerun, the native environment and the default M02 and PC-345K pair. The [portable path](../../../engine/crates/solid-moldflow/src/openfoam.rs#L749) loads the M02 shell, evaluates the default gates and [reports a fallback](../../../engine/crates/solid-moldflow/src/openfoam.rs#L833). The [mesh loader](../../../engine/crates/solid-moldflow/src/lib.rs#L49) can construct a portable shell without a source STL. A fallback report cannot establish a new native volumetric solve for the currently selected solid. I did not run an external solver. Neither the 3D solve nor the gate-drag tool was called during the recorded Studio workflows. Treat the missing Studio integration separately from available backend code.
