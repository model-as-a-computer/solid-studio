# 4 · Wall sizing, datum locks, pins and physical fit

[Walkthrough](walkthrough.html#287) · [All ADRs](README.md) · [Process stations](03-processes.md) · [Ship](05-delivery.md)

I used the robot, the drone and controlled geometry from [fixtures.py](fixtures.py). These are **tests of the software's internal consistency**. No independent physical measurements, material certifications or finite element benchmarks were performed. A and B event numbers refer to [recorded application calls](engine-events.json).

## Three primary actions route to the hidden process

**P0 · Engineering controls can commit an unrelated operation.** On the robot in Adapt, choose injection molding and switch to one of the three engineering tabs. Leave the process selected. Test the large lower-right button and the adjacent secondary action separately.

| Visible tab | Primary action and actual effect | Secondary action and actual effect |
|---|---|---|
| 壁厚反算 · Wall | Apply SLS [293](frames/293.png) writes `base_link_mold_dfm.stl` [294](frames/294.png). Even with rejected SLA selected, the footer writes the mold STL [299](frames/299.png). | Next, Datum, leaves the wall screen up and reports cooling [298](frames/298.png). |
| 基准公差 · Datum | Lock all datums [315](frames/315.png) writes the same molding file. | Go to Fit [316](frames/316.png) stays on Datum. |
| 物理试装 · Fit | Fix and retest [323](frames/323.png) writes the molding file and leaves two clashes. | Go to Ship [324](frames/324.png) opens cooling behind Fit. |

The tab buttons and left-hand controls work independently. The footer handlers at [app.rs:4568](../../../studio/src/app.rs#L4568) and [app.rs:4601](../../../studio/src/app.rs#L4601) branch on stage and process, skipping the engineering subtab. Route every label and click through the same action definition. Test all process × subtab combinations and assert both the requested action and absence of unrelated writes.

## ADR-21 · Wall sizing

At 1 kg, choose `base_link` [287](frames/287.png), click a surface [288](frames/288.png) and cycle CNC [289](frames/289.png), FDM [290](frames/290.png), SLA [291](frames/291.png) and SLS [293](frames/293.png). The left Apply correctly blocks SLA [292](frames/292.png). Next and previous change the part [295](frames/295.png) [296](frames/296.png). Applying SLS from the left control [297](frames/297.png) changes the quote. Back on Import, the locked group still shows injection molding [301](frames/301.png). No selectable fixed and loaded face pair, adjustable threshold or five load cases appeared in this station.

**P0 · Applying a failed design produces a success check.** In Import, send `查看20kg末端负载受力热图` [302](frames/302.png), then return to the same part in Wall. The visible target is at most 1.0 mm deflection and at least 2.5× safety.

| Option | 1 kg display | 20 kg display | Actual behavior |
|---|---:|---:|---|
| PA12-GF SLS | 0.48 mm | 5.27 mm | Recommended, 4.4 mm and two ribs. The dial is red [303](frames/303.png). Left Apply confirms the value with a check [304](frames/304.png). |
| PA12-CF FDM | 0.55 mm | 6.33 mm | The 5.2 mm option [305](frames/305.png) can also be applied [306](frames/306.png). |
| 6061 CNC | 0.05 mm | 0.99 mm | Within the displayed deflection target [307](frames/307.png). |
| SLA | 1.42 mm | — | The standard resin row was rejected at 1 kg. |

Three different operations are being presented as one calculation.

1. [v3_engine.rs:411](../../../studio/src/v3_engine.rs#L411) uses a bounded beam approximation and an iterative search. The starting safety factor is capped at 0.95 and original deflection floored at 1.48× the limit [v3_engine.rs:452](../../../studio/src/v3_engine.rs#L452). The SLA result is forced to at least 1.42× the limit [v3_engine.rs:506](../../../studio/src/v3_engine.rs#L506). SLS is always flagged as recommended [v3_engine.rs:522](../../../studio/src/v3_engine.rs#L522). FDM strength direction, resin creep and a moving gauge are visible. A full Hex8 solution tied to the selected faces is absent from the displayed result.
2. [state.rs:1623](../../../studio/src/state.rs#L1623) sends `load_kg`. The [handler](../../../engine/crates/solid-cli/src/mcp.rs#L2668) reads `load_n` and defaults to 19.62 N. **Both** 1 and 20 kg returned 19.62 N and 0.026 mm in A232 and A250. On multi-shell STL the request can fail entirely. B22 requested `m03_01` while the engine graph contained `m03_part_…` IDs. Studio still reported 0.07 mm [433](frames/433.png). B6 on the drone is a separate instance [410](frames/410.png).
3. [state.rs:1697](../../../studio/src/state.rs#L1697) checks the eliminated flag and changes assignment, decision and a boolean. It does not write thickness, ribs, orientation or a corresponding changed solid. [state.rs:4358](../../../studio/src/state.rs#L4358) never replaces these estimates with the engineering response.

**ADR calibration case.** In a fresh robot session, search `upper` [387](frames/387.png) and choose `left_upper_arm` [388](frames/388.png). At the default 1 kg, SLS [389](frames/389.png) gave 1.8 mm and 92 g, CNC [390](frames/390.png) 1.2 mm and 126 g, FDM [391](frames/391.png) 2.4 mm and 128 g, and rejected SLA [392](frames/392.png) 2.4 mm and 1.42 mm deflection. The [ADR's example](../../product/PRD_AND_ADR.md#L392) gives 2.6 mm/31 g, 1.8 mm/38 g, 3.6 mm/44 g and 5.0 mm/1.85 mm respectively. Its load and boundary setup is insufficient to make those exact numbers a regression oracle. The reproducible defect is that A301 and A303 used 19.62 N and a 2.0× target while the screen still said 1 kg and 2.5× after the response [395](frames/395.png). The 110.844-second slice A300 preceded both calls.

**Required test.** Make the fixed face, load face, force in N, material, orientation, solver version and limits part of a revision. Return “no feasible option” when needed. Every applied result should have a new mesh or solid, independently measured thickness and a successful rerun on that geometry. Verify that an error or stale result cannot unlock release.

## ADR-22 · Datum locks and spatial edits

The automatic robot view [308](frames/308.png) shows an Ø38 H7 datum, an Ø88 flange, 24 inserts and the clearance matrix. A258 returned 145 datums, 12 inserts and 102 offset rules. A summary can show fewer features, but an insert count and a specific dimension must reconcile. I used geometry with known answers to eliminate that ambiguity.

| Input | Studio | Actual MCP response |
|---|---|---|
| Mechanical assembly [429](frames/429.png), rectangular bearing block with one concentric Ø22 bore, cover and arm, no screw holes | Ø37 H7, Ø24 flange and six M3 inserts [434](frames/434.png) | B23 correctly measured one Ø22.00 H7 bore at (30, 26, 12) mm, zero inserts, one rule. |
| One closed 58 × 32 × 12 mm cuboid with no holes [449](frames/449.png) | Ø59 H7, Ø20 flange and four M3 inserts [450](frames/450.png) | B39 returned zero datums, inserts and offsets. |

**P0 · Unverified features are presented as locked.** [v3_engine.rs:648](../../../studio/src/v3_engine.rs#L648) samples cylindrical candidates. Fallback dimensions come from the bounding box [v3_engine.rs:697](../../../studio/src/v3_engine.rs#L697) and the insert count is clamped to 4–24 [v3_engine.rs:707](../../../studio/src/v3_engine.rs#L707). An empty feature set must remain empty. Display the returned face IDs, tolerances, hole dimensions and actual process pairs. Prove the lock survives draft, shelling and export by checking the manufactured surfaces. A generic matrix cannot establish applied bilateral compensation.

**P1 · Pins are useful annotations but edits disappear.** Type `保留此处装配间隙0.8mm` [309](frames/309.png) and click the base [310](frames/310.png). Click the wrist with `核对腕部螺孔` [311](frames/311.png). Both hits identify the right components. The plus button [312](frames/312.png) uses a predefined location [app.rs:3991](../../../studio/src/app.rs#L3991), whereas surface mode picks a point [viewport3d.rs:5237](../../../studio/src/viewport3d.rs#L5237). Explode and rotate [313](frames/313.png) [314](frames/314.png) and switch back from Fit [331](frames/331.png). The pins remain in the session. [state.rs:1750](../../../studio/src/state.rs#L1750) appends a record with `applied: false`. There was no editable recipe, feature history or visible geometry change.

For a persistence check, I put `此处改Ø22H7锁基准禁拔模` on the mechanical block [446](frames/446.png), saved [447](frames/447.png), closed and restarted the isolated app. B37 returned `no_active_project`. The project reopened with **2/3 FDM decisions at ¥145** [472](frames/472.png), zero pins [473](frames/473.png) and two clashes [474](frames/474.png). It had been confirmed **3/3 SLS at ¥195** [444](frames/444.png) with no clashes. Saving text in chat is insufficient to reconstruct the engineering revision.

## ADR-23 · Interference, yield and contact

Enter Fit directly [317](frames/317.png) [318](frames/318.png), run snap press [319](frames/319.png) and sweep [321](frames/321.png), use the **left** repair action [325](frames/325.png) [326](frames/326.png), repeat the motions [327](frames/327.png) [328](frames/328.png), then Undo [329](frames/329.png) and redo the repair [330](frames/330.png). The animations and undo are responsive. The numbers disagree across the views and the engine.

| Robot indicator | Studio before → after repair | Engine on this assembly |
|---|---|---|
| Clashes | 2 → 0 | 24 → 0 in A265 and A274 |
| Yield over 1,000 trials | 88.3% → 99.9% | 0.0% → 99.1% in A266 and A275 |
| Cpk | 0.41 → 1.62 | −1.00 → 1.28 |
| Snap force | 27.6 → 18.4 N, both called comfortable | 22.05 N. The ADR gives 12–25 N. |
| Sweep clearance | 0.3 → 1.4 mm | 0.15 mm |
| Tip drift | 0.68 → 0.31 mm | 0.576 mm at 1 kg, `tip_drift_pass: false` in A267–268 |

**P0 · Controlled counterexamples.** The following two-part tests use identical blocks, varying only the X position of the second. The first has a 100 mm gap, the second a 10 mm overlap. No repair was run before the sweep.

| Input | Studio initial fit and motion | Engine static fit | Engine contact |
|---|---|---|---|
| 100 mm apart [459](frames/459.png) | Two clashes at −0.14 and −0.10 mm, 89.7%, 0.3 mm sweep [460](frames/460.png) [461](frames/461.png) | B47, zero clashes, 99.586 mm deformed clearance | B49, 100 mm |
| 10 mm overlap [463](frames/463.png) | **Identical values** [464](frames/464.png) [465](frames/465.png) | B51, one clash, −10.188 mm deformed clearance | B53, **all frames clear**, +0.15 mm |
| Single solid box, no joints | One clash, 89.2%, 27.6 N “comfortable” [451](frames/451.png) [452](frames/452.png). Fix produces 99.9% and Cpk 1.62 [453](frames/453.png). | B40 inserts a virtual `plain_datum_fixture` | B42 reports a snap test even without a snap. |

- Studio does run a seeded sampling loop [v3_engine.rs:884](../../../studio/src/v3_engine.rs#L884). It sums deviations for only four parts, chooses target means, derives the clash display separately and restricts the post-repair rate to 99.1–99.9% [v3_engine.rs:979](../../../studio/src/v3_engine.rs#L979). Force, clearance and drift have preset pre/post values. The chart draws Gaussian curves from these fitted parameters [monte_carlo_chart.rs:268](../../../studio/src/monte_carlo_chart.rs#L268), without displaying the actual engine trial bins. [state.rs:1788](../../../studio/src/state.rs#L1788) sets a compensation flag. A pass needs a measured geometric change and an independent rerun.
- The engine makes a [virtual single-part pair](../../../engine/crates/solid-moldflow/src/assembly_fit.rs#L98), sets [post-repair distribution parameters](../../../engine/crates/solid-moldflow/src/assembly_fit.rs#L544), [clamps insertion force to 12.5–24.5 N](../../../engine/crates/solid-moldflow/src/assembly_fit.rs#L750) and [substitutes assumed clearance for initial overlaps](../../../engine/crates/solid-moldflow/src/assembly_fit.rs#L875). This last condition explains why a genuine initial collision can pass the path audit. A solver with an assumed compensation needs to distinguish that hypothetical state from an actual assembled mesh.

**Required test.** Run these three controls on each revision. Require a true “no pair” state, correct signs for the two gaps and a failing first frame when solids intersect. Record each tested pair and worst frame. Only an actual, verified repair can clear the warning. A stage with no applicable snap feature should not generate an insertion-force verdict.
