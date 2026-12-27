# 2 · Allocate, Octos and the link to Adapt

[Walkthrough](walkthrough.html#047) · [All ADRs](README.md) · [Projects](01-projects.md) · [Process stations](03-processes.md)

Start with the 28-part Adora assembly, 200-unit quantity and default hybrid strategy. Follow the green Import action into Allocate. Keep both docks open. Screens are the app's own output. The [engine log](engine-events.json) separately records what the local engine received and returned.

## Quantities and strategy

**Working.** The four buttons recompute the cost display. The process and cost heatmap modes switch [059](frames/059.png) [060](frames/060.png). The three strategy controls change assignment colors, projected tooling and total [066](frames/066.png) [067](frames/067.png) [068](frames/068.png). These are meaningful advances toward the staged workflow of ADR-18.

| Quantity | 50 [048](frames/048.png) | 200 [051](frames/051.png) | 1,000 [049](frames/049.png) | 5,000 [050](frames/050.png) |
|---|---:|---:|---:|---:|
| Displayed hybrid unit estimate | ¥14,333 | ¥9,872 | ¥8,496 | ¥8,027 |
| Six-dimension score | 93 | 93 | 93 | 89 |
| Reported automatic eliminations | 15 | 13 | 13 | 6 |

Cycle the conditions through drop [052](frames/052.png), torque [053](frames/053.png), precision [054](frames/054.png) and cantilever [055](frames/055.png). Cycle the finish through optical [056](frames/056.png), functional [057](frames/057.png) and consumer [058](frames/058.png). Conditions affect the score. The finish changes labels, though the overall score stayed 93 for these captures. SLS and purchased parts have separate colors. The cost curves replace most of the original Pareto experience. There is no synchronized three-candidate ghost comparison.

**P1 · Two of four business inputs are incomplete (ADR-20).** The user can change the initial quantity, template and finish. The scale quantity remains a preset 2,000, even with first batch 5,000. The budget display and locked-parts count are labels. I found no control to set a budget cap, lock selected individual parts for the advisor or define a custom load face. The two different locks, manufacturing groups and advisor exclusions, serve different purposes. [v3_engine.rs:91](../../../studio/src/v3_engine.rs#L91) initializes an empty exclusion list and automatic cap. [v3_engine.rs:246](../../../studio/src/v3_engine.rs#L246) inserts elimination counts when the matching count is zero. Require identifiable eliminated options with part, cause and constraint. A risk count should be able to be zero.

I tested the chart itself in addition to the preset buttons. At 1920 × 1080 [519](frames/519.png), clicking the central region selects 1,000 [520](frames/520.png). A second nearby band still selects 1,000 [521](frames/521.png). Near the left it selects 50 [522](frames/522.png). [tco_chart.rs:231](../../../studio/src/tco_chart.rs#L231) snaps to the preset nearest on a logarithmic scale. Returning to 200 [523](frames/523.png) restores the estimate. See [small-window failures](06-inputs.md).

## The wrong row changes

**P0 · A process selection can edit a different manufacturing unit.** Use the default configuration. In [060](frames/060.png) the fourth row reads FDM. Click its FDM process pill. The receipt at [061](frames/061.png) says the precision appearance unit changed to injection molding. On Import [062](frames/062.png), the FDM group still has 4 parts and the formerly SLA group is now molding. Undo correctly restores this change [063](frames/063.png). Double-click the SLA row's name [064](frames/064.png) and the app opens **FDM, left finger a** [065](frames/065.png).

I repeated this with **all six pills** after release, using Undo between trials. The first three correctly targeted mold, CNC and SLS [365](frames/365.png) [366](frames/366.png) [367](frames/367.png) [368](frames/368.png). FDM changed appearance [369](frames/369.png). SLA changed internal brackets to SLA [370](frames/370.png). Purchased left the quote unchanged [371](frames/371.png). The list is populated from advisor buckets in fixed process order [app.rs:892](../../../studio/src/app.rs#L892). The row title and pill handlers use the same integer as a rank in a list of units sorted by current cost [app.rs:3847](../../../studio/src/app.rs#L3847) [app.rs:3884](../../../studio/src/app.rs#L3884) [state.rs:2472](../../../studio/src/state.rs#L2472). The mapping changes with the model and the previous edit. Bind a concrete unit identifier to each action. A row aggregating several units needs an explicit drill-down, including a valid empty state.

**P0 · Multiple prices and risk estimates describe one decision.** At [047](frames/047.png), the left list has 15 SLS and zero SLA parts while the actual graph [046](frames/046.png) has 10 and 2. Its budget margin is ¥653, while the lower card says ¥790. The advisor derives a cap from 107% of its own result [v3_engine.rs:255](../../../studio/src/v3_engine.rs#L255). The TCO display derives another from 108% of a 200-unit baseline [model.rs:1849](../../../studio/src/model.rs#L1849). After Apply [069](frames/069.png), the receipt says ¥9,327 and the total says ¥9,717. The same discrepancy recurs in a fresh process [094](frames/094.png). Candidate estimates can differ from the current plan, but each view needs an explicit revision, input set and reconciliation. The primary action labeled “lock allocation” simply opens the molding tab [app.rs:4601](../../../studio/src/app.rs#L4601), even for a selected FDM finger [137](frames/137.png).

## Engine failure behind a successful recommendation

**P0 · The bundled MCP process exits during a normal user action.** Open the robot, go to Allocate and click the recommended mix [094](frames/094.png). Studio posts success. The real helper produced no reply and exited. A later frame [097](frames/097.png) still reads `MCP 65`. Sending the captured request and usual handshake to a separate, unmodified copy of the helper reproduced exit code 101. The process reported `min = 0.6, max = 0.5` in `solid_deliver::mdo_advisor::mdo_recommend_process_mix`.

- The [engine wall calculation](../../../engine/crates/solid-deliver/src/mdo_advisor.rs#L309) permits 0.5 mm as the upper bound of an interval starting at 0.6 mm. Validate thin or degenerate geometry before clamping and return an explicit part-level error. Include the shipped robot and a thin plate in the regression.
- Studio [state.rs:1568](../../../studio/src/state.rs#L1568) applies a local result before sending the call. It sends `first_batch`. The [server](../../../engine/crates/solid-cli/src/mcp.rs#L2612) accepts `initial_batch` or `batch_qty` and otherwise uses 100. The request also omits scenario, finish, budget, safety target and exclusions. This mismatch exists independently of the crash.
- The worker exits its read loop on EOF [octos_bridge.rs:426](../../../studio/src/octos_bridge.rs#L426) without a disconnect event. [state.rs:4358](../../../studio/src/state.rs#L4358) never applies an advisor response. On disconnect, stop representing a cached tool count as connectivity. Report which answers are local estimates and revalidate the exact edited revision before committing.

## Octos and design review

The right panel accepts typed text, Return and the send arrow. The `+` control starts a fresh chat [108](frames/108.png). The 65% peel chip operates on the real assembly [109](frames/109.png). A compound Chinese prompt changes both peel and progress coloring [111](frames/111.png). In Adapt the shortcuts change with the active process, for example reslice, demold and five-axis machining [118](frames/118.png) [119](frames/119.png) [120](frames/120.png). The 1,000-unit and zero-tooling shortcuts work in Allocate [121](frames/121.png) [122](frames/122.png). These tests exercised the built-in interpreter. A local Octos CLI was unavailable, and the fallback disclosed it for `redo` [116](frames/116.png). No external model was queried.

**P1 · A forbidden edit can run immediately (ADR-04).** In a 200-unit project, send `不要改成5000台` and `可以改成5000台吗？` [112](frames/112.png) [113](frames/113.png). Both leave the project unchanged. Send `不允许改成5000台` (“changing to 5,000 is forbidden”). The input and changed quantity appear together [114](frames/114.png). `undo` restores 200 [115](frames/115.png). [state.rs:4914](../../../studio/src/state.rs#L4914) matches a small phrase list before routing by keywords. Require an explicit affirmative interpretation and a reviewable diff for mutations. No real print command was tested. Ordinary questions can also receive a generic cancellation acknowledgement rather than an explanation.

**P1 · Follow and undo semantics diverge from the controls.** With Follow on, asking to highlight `@right_forearm` opens the FDM station [117](frames/117.png). Turn Follow off, ask for `@left_finger_a` and the app still navigates to FDM [128](frames/128.png). [state.rs:4130](../../../studio/src/state.rs#L4130) routes part matches there unconditionally. There is no equivalent of the proposed ghost preview, accept/decline and temporary inspection tab. In the optimizer run, Undo after A → B → C returns to the earlier **1,000-unit hybrid** [127](frames/127.png), skipping B. The optimizer [state.rs:1193](../../../studio/src/state.rs#L1193) changes assignments and marks them committed without first pushing an undo entry. Its plan badge can remain “applied” after undo and new chat [142](frames/142.png).

### Ask for three plans under ¥10,000 at 200 units and 1 kg

The optimizer chip changes the visible batch from 1,000 to 200 while the previous ¥24,224 figure remains [122](frames/122.png) [123](frames/123.png). Compare the three user-visible plan buttons, the total immediately after each click, and the response from the real `octos_optimize_design` call.

| Plan | Quoted [123](frames/123.png) | Applied total | Local helper response |
|---|---:|---:|---:|
| A · no mold | ¥23,996 | ¥25,528 [124](frames/124.png) | ¥5,302.05 |
| B · balanced, starred in UI | ¥10,423 | ¥11,844 [125](frames/125.png) | ¥5,302.05 |
| C · steel | ¥18,024 | ¥21,205 [126](frames/126.png) | ¥7,940.59 |

The engine recommended **A**. Studio starred **B** and all its candidate prices exceed the requested cap. [state.rs:1092](../../../studio/src/state.rs#L1092) applies projected savings of 6%, 12% and 15% respectively. The applied total omits those savings. The receipt can show two prices in the same sentence. The server and UI differ even on the reported risk factors. Evaluate one set of alternatives per revision and distinguish an infeasible target from a recommendation. Validate deltas after actual geometry and process changes.

## Safety display and load cases

At 0.5 kg, 1 kg and 2 kg, the stress pane reported four [131](frames/131.png), five [134](frames/134.png) and twelve [132](frames/132.png) at-risk parts respectively. The 2 kg view said **0.18×**. Without changing the design or load, Allocate displayed **2.1×** [133](frames/133.png). That value is literal text [app.rs:288](../../../studio/src/app.rs#L288). The local computation [model.rs:1963](../../../studio/src/model.rs#L1963) uses a section estimate, caps stress at 165 MPa and flags values under 1.5×. The traced `fea_analyze_load` calls sent a `.meshbin` file as `mesh_path` and returned `No triangles parsed from STL`. There was no indication of this failure in the displayed results.

At 1 kg the reinforcement button marks the assembly safe at **1.74×** [135](frames/135.png), below the 1.8× threshold in [ADR-18](../../product/PRD_AND_ADR.md#L348) and the optimizer's 2.0× target. Undo also changes the quantity from 1,000 to 200 [136](frames/136.png). [state.rs:1969](../../../studio/src/state.rs#L1969) changes assignments directly. **P0 · Treat these readings as provisional until all panels use the same validated geometry, load, threshold and engine response.** These are observations of inconsistent displayed data. No physical strength or suitability has been independently established.
