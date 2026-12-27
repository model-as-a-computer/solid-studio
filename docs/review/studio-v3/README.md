# Solid Studio v3.0 · Headless product review

**Hold production release.** The desktop app is useful for inspecting geometry, comparing options and exploring process animations. I would keep it in an isolated evaluation workspace. Opening a project can substitute another model. A successful save can lose work. A formally approved package can contain failed files, a stale job or parts from another product.

[Open the interactive walkthrough](walkthrough.html) · [Start with the formal approval](walkthrough.html#353) · [Browse 58 findings](walkthrough.html#issues) · [Download CSV](findings.csv) · [Reproduce the tests](method.md) · [Evidence checks](verify.py)

I used the shipped macOS app and its real helpers. **650 original screenshots** cover 40 hidden launches, including the interactive journey, command-line entry points and geometry controls. Three further replay runs checked reproducibility. In the main journey I exercised all **256 distinct actionable control IDs** captured in the semantic trees. That measures reachability. The verdicts below compare intent, screen, actual engine reply and saved output. No native builds, external model calls, vendor submissions or physical printing were part of the review.

## The release decision

The [ADR-24 acceptance rule](../../product/PRD_AND_ADR.md#L433) requires a robot, a pure STEP electronics assembly and a mechanical assembly to complete ADR-20 through ADR-24 without product changes. **0 of 3 passed end to end.** The electronic enclosure required matching prebuilt OCCT libraries in the test copy before it could load. With them, it failed later checks too.

| Case | Decisive observations |
|---|---|
| 28-part Adora Nano with its matching meshes | Apply Mix [094](frames/094.png) killed the engine. After restarting I completed the remaining stages. Studio showed **8/8** and a formal pass [353](frames/353.png). The final manifest said **7/8**, 28 parts pending and nine files invalid. |
| Four-solid STEP enclosure, no URDF | The model opened [533](frames/533.png). Editing the tray [564](frames/564.png) and lid [569](frames/569.png) separately produced the whole four-solid assembly each time. Two writers alternated manifest formats [551](frames/551.png) [552](frames/552.png). |
| Mechanical bearing block, arm and cover, no URDF | The known Ø22 bore became Ø37 [434](frames/434.png). I approved three SLS parts [442](frames/442.png) [444](frames/444.png). Procurement listed three FDM parts. The pack had three FDM archives and no SLS archive. |

[See all 15 domain-by-decision comparisons](06-inputs.md). I used controlled geometry to test generalization. These observations establish failures in this release and do not certify a physical design.

### What the 8/8 label means for the robot

The original [Adora brief](../../product/PRD_AND_ADR.md#L5) fixes the base, appearance, reach, actuation and performance requirements. The [eight functional gates](../../product/PRD_AND_ADR.md#L46) and [ADR-08](../../product/PRD_AND_ADR.md#L204) ask for more than a file list. Newer decisions extend the deliverables. I found no explicit retirement of the original robot constraints.

| Required proof on the released revision | Evidence from the formal run |
|---|---|
| Unchanged 460 mm mounting position and industrial exterior, retained reach and STS3250 compatibility | The eight recorded engine gate names cover other tests. No corresponding before/after measurements or actuator compatibility report was indexed. This leaves preservation unverified. |
| At least 300 g at full reach with ≤3.5 mm deflection, and 352° clear motion | A stress overlay and a generic sweep are available. The release index does not record these boundary conditions and results. Even the separate 1 kg contact test failed the drift limit. |
| Watertight printed geometry, CNC accessibility, aluminum and steel DFM | Nine indexed items failed. The folder held two NC programs, four molded STEP files and only the assembly PDF. There was no per-part CNC drawing PDF in this package. |
| Closed BOM including 96 inserts and an updated URDF | The [actual PDF](documents/353-robot-assembly.pdf) says 12 inserts. The procurement CSV has three process rows and no matching insert breakdown. The 118-file inventory contains no URDF or final ZIP. I found no updated URDF handoff control. I did not write to an external simulator. |

The engineering checks and approval UI need the same versioned acceptance list. A missing check should be marked unverified, even when the local files exist.

## Highest-priority defects

P0 means a release blocker because the user can lose work, get the wrong product, approve a failed result or issue a wrong file. P1 means a substantial workflow, decision or usability failure. The [issue register](findings.csv) separates 56 Studio observations from two independent engine controls. Its 58 rows are reproduction and acceptance cases. Multiple cases can share a root cause. Numbered links open raw frames. In the [viewer](walkthrough.html), use the arrow keys or search for a part, action, ADR or frame.

| Priority | Reproduction and impact | Required change |
|---|---|---|
| P0 | [Open steel without the sibling robot assets](01-projects.md) [604](frames/604.png) [605](frames/605.png) [606](frames/606.png). It loads the drone. Entering Ship adds 21 drone files to the seven robot files. All three sample projects took the fallback. | Bind projects to explicit source identities. When unresolved, ask for the missing asset and prohibit writes. |
| P0 | [Save and reopen](01-projects.md) [070](frames/070.png) [071](frames/071.png) [073](frames/073.png). Assignments revert. Save and Continue closes on a rejected engine save [103](frames/103.png). Discard can keep a changed quantity [078](frames/078.png). | Use one durable project transaction. Keep dirty state until it succeeds. Restore the saved revision on discard. |
| P0 | [Apply the robot recommendation](02-decisions.md) [094](frames/094.png). The helper exits 101. The app shows success. Clicking the FDM row also changes the wrong unit [061](frames/061.png) [062](frames/062.png). | Fix the invalid solver range, detect a dead worker, reconcile tool schemas and use stable IDs. |
| P0 | [Use the main Wall, Datum or Fit button](04-engineering.md) [294](frames/294.png) [315](frames/315.png) [323](frames/323.png). Each writes molding geometry. Even left-panel Apply accepted 5.27 mm against a 1 mm limit [304](frames/304.png). | Route by the active subtab. Block invalid choices and require a measured geometry delta. |
| P0 | [Compare two blocks](04-engineering.md) [460](frames/460.png) [464](frames/464.png). A 100 mm gap and a 10 mm overlap show the same clashes. A single block reports snap force [452](frames/452.png). | Require actual pairs, propagate computed values and verify every frame against known geometry. |
| P0 | [Commit, export and compare](05-delivery.md) [351](frames/351.png) [353](frames/353.png). Human confirmation changes the compensation flag. The engine rejection does not reach the release decision. | Publish only the validated, immutable revision. One writer must own the BOM, manifests and all process files. |
| P0 | [Change 1,000 to 5,000 while exporting](05-delivery.md) [586](frames/586.png) [589](frames/589.png). The approved 5,000-unit view has 1,000 in both manifests. [Reuse a filename](07-startup.md) [F06](frames/F06.png) [F07](frames/F07.png). A 90-layer part inherits a ten-layer job. | Reject stale completions. Key outputs and caches by geometry, settings, transformation and revision. |
| P0 | [Commit a 200 mm bar](07-startup.md) [G03](frames/G03.png) [G04](frames/G04.png) [G06](frames/G06.png). Studio publishes a 109.58 mm toolpath span, then the engine replaces it with 199.58 mm. | Keep previews out of the release path. Validate decoded full-size outputs against the source. |
| P0 | [Queue in virtual mode](05-delivery.md) [424](frames/424.png) [590](frames/590.png) [E16b](frames/E16b.png). Three explicit volume rejections look accepted. Form 4 and UnionTech jobs use Bambu. | Require explicit profile and status agreement, retain queue history and block rejected or unapproved work. |
| P1 | [Resize Allocate](06-inputs.md) [507](frames/507.png) [503](frames/503.png). At 1167 px with both docks the chart repeatedly panics. 1168 draws. Below this width other views also lose actions. | Make charts and toolbars adapt to available space. Regression-test narrow windows, focus, dialogs and recovery. |

## ADR-by-ADR judgment

I used the [product registry](../../product/PRD_AND_ADR.md) and [detailed interaction spec](../../ux/HD_DESIGN_SPEC.md). The later ADR-16 and ADR-18 take precedence for layout, stage names and batch presets. ADR-20 and ADR-24 extend manufacturing to five processes. Purchased hardware is an additional category. I did not penalize the product for replacing the early stage names or for using 50 instead of 2,000 in the four buttons. I retained unresolved earlier requirements as gaps.

**1 working · 6 partial · 2 gaps · 15 blocked.** Working refers to the scoped behavior shown. Partial means useful functions are present with specific omissions. Gap means the central interaction was unavailable through the tested app. Blocked means a demonstrated fault defeats the decision. An ADR may contain many successful individual controls and still be blocked.

| ADR and decision | Result | What I could verify | App evidence |
|---|---|---|---|
| [01 · Canvas and four stages](../../product/PRD_AND_ADR.md#L124) | **Partial** | Four stages and focus mode work. The default center spans about 56% at 1440 px. The later three-column layout competes with the original 68% goal. | [003](frames/003.png) [012](frames/012.png) [014](frames/014.png) · [Steps](01-projects.md) |
| [02 · Import and confirm intent](../../product/PRD_AND_ADR.md#L136) | **Partial** | URDF and STL load. STEP needs local libraries. No multi-asset diagnosis or three-card constraint confirmation appeared. | [001](frames/001.png) [401](frames/401.png) [533](frames/533.png) · [Steps](06-inputs.md) |
| [03 · Preserve, Avoid and Grow](../../product/PRD_AND_ADR.md#L147) | **Gap** | A click can select a part or place a pin. I found no spatial zone editor or in-place constraint prompt. | [036](frames/036.png) [310](frames/310.png) · [Steps](01-projects.md) |
| [04 · Octos and reversible proposals](../../product/PRD_AND_ADR.md#L158) | **Blocked** | Prompt shortcuts and some reversals work. A prohibition changed the batch immediately. No consistent preview, accept and decline cycle protected edits. | [114](frames/114.png) [117](frames/117.png) [128](frames/128.png) · [Steps](02-decisions.md) |
| [05 · Tradeoffs and design comparison](../../product/PRD_AND_ADR.md#L170) | **Partial** | Quantity curves and three plan cards respond. The cost versus deflection frontier and synchronized 3D candidate comparison are missing. | [047](frames/047.png) [123](frames/123.png) [519](frames/519.png) · [Steps](02-decisions.md) |
| [06 · Explain and repair DFM risks](../../product/PRD_AND_ADR.md#L181) | **Blocked** | Variants and warnings are visible. Accepting shelling produced the unchanged mesh. A part can acquire a success indicator without the requested change. | [189](frames/189.png) [251](frames/251.png) [257](frames/257.png) · [Steps](03-processes.md) |
| [07 · Grouped BOM and tooling ramp](../../product/PRD_AND_ADR.md#L192) | **Blocked** | The FDM pill changed the appearance group. Group totals disagree across allocation, assembly and procurement. The ramp is interactive. | [060](frames/060.png) [061](frames/061.png) [062](frames/062.png) · [Steps](02-decisions.md) |
| [08 · Eight release gates](../../product/PRD_AND_ADR.md#L204) | **Blocked** | Human confirmation bypasses measurement. The robot displays 8/8 while its manifest records 7/8 and invalid files. | [351](frames/351.png) [353](frames/353.png) [470](frames/470.png) · [Steps](05-delivery.md) |
| [09 · Semantic zoom and frozen interfaces](../../product/PRD_AND_ADR.md#L217) | **Partial** | Double-click, part and group focus and fullscreen work. I could not drill down four persistent levels with parent interfaces frozen and deltas propagated. | [037](frames/037.png) [138](frames/138.png) [141](frames/141.png) · [Steps](01-projects.md) |
| [10 · Gate and mold-flow optimization](../../product/PRD_AND_ADR.md#L229) | **Partial** | The app runs some OCCT edits with dependencies present. Dragging or scrubbing fill did not relocate a gate, compare four solutions or update cost from physics. | [259](frames/259.png) [261](frames/261.png) [564](frames/564.png) · [Steps](03-processes.md) |
| [11 · Project identity and lifecycle](../../product/PRD_AND_ADR.md#L244) | **Blocked** | Steel opened the drone without its asset library. Even with robot assets, a saved allocation disappeared. A rejected save closed the project. | [605](frames/605.png) [073](frames/073.png) [103](frames/103.png) · [Steps](01-projects.md) |
| [12 · Interactive Metal viewport](../../product/PRD_AND_ADR.md#L259) | **Partial** | Real geometry, orbit, zoom, pan, selection and section views work. I found no direct surface gate manipulation or free plane control. | [023](frames/023.png) [038](frames/038.png) [261](frames/261.png) · [Steps](01-projects.md) |
| [13 · Native 3D mold-flow reconciliation](../../product/PRD_AND_ADR.md#L274) | **Gap** | No native three-way comparison or field playback appeared in Studio. The engine has separate native and cached paths. | [258](frames/258.png) [260](frames/260.png) [261](frames/261.png) · [Steps](03-processes.md) |
| [14 · Direct print and verification](../../product/PRD_AND_ADR.md#L286) | **Blocked** | Toolpaths and virtual jobs exist. The wrong profile is sent. Two rejected jobs appear accepted. No physical printer was used. | [347](frames/347.png) [424](frames/424.png) [590](frames/590.png) · [Steps](05-delivery.md) |
| [15 · Universal assemblies and locked groups](../../product/PRD_AND_ADR.md#L298) | **Blocked** | Peeling, progress colors and bead previews work. A locked group split. Forty disconnected bodies became 36 in Studio. | [178](frames/178.png) [179](frames/179.png) [477](frames/477.png) · [Steps](03-processes.md) |
| [16 · Independent workbench and Octos docks](../../product/PRD_AND_ADR.md#L311) | **Working** | At 1440 × 900 the central model and independently collapsible panels work. The specific compact-window failures are tracked under layout. | [012](frames/012.png) [013](frames/013.png) [017](frames/017.png) · [Steps](01-projects.md) |
| [17 · Process animation and editable DFM](../../product/PRD_AND_ADR.md#L325) | **Blocked** | FDM, CNC, resin, molding and powder have distinct interactive stages. Preserving a square corner still requested a 3 mm fillet. | [191](frames/191.png) [193](frames/193.png) [205](frames/205.png) [249](frames/249.png) · [Steps](03-processes.md) |
| [18 · Import → Allocate → Adapt → Ship](../../product/PRD_AND_ADR.md#L342) | **Blocked** | The sequence, four batch buttons and three strategies work. The same load receives incompatible safety factors. Narrow Allocate views stop drawing. | [048](frames/048.png) [066](frames/066.png) [133](frames/133.png) [507](frames/507.png) · [Steps](02-decisions.md) |
| [19 · Cooling, warpage and ejection](../../product/PRD_AND_ADR.md#L361) | **Blocked** | I cycled 50 materials. The UI can turn green while cooling and ejection calls return errors. Warpage FEA was absent from the trace. | [263](frames/263.png) [267](frames/267.png) [274](frames/274.png) · [Steps](03-processes.md) |
| [20 · Six-factor process advisor](../../product/PRD_AND_ADR.md#L376) | **Blocked** | Robot advice killed the helper. Successful calls used 100 instead of the requested 200. Scale, budget and exclusions lack effective controls. | [094](frames/094.png) [431](frames/431.png) [537](frames/537.png) · [Steps](02-decisions.md) |
| [21 · Wall and rib sizing](../../product/PRD_AND_ADR.md#L388) | **Blocked** | A visible 5.27 mm deflection passed a 1 mm limit. A kilogram field never set the engine’s force. Wall Apply in the footer wrote molding geometry. | [294](frames/294.png) [304](frames/304.png) [389](frames/389.png) · [Steps](04-engineering.md) |
| [22 · Datum locks, offsets and pins](../../product/PRD_AND_ADR.md#L399) | **Blocked** | The known Ø22 bore appeared as Ø37. A solid block acquired locked features. The annotated edit did not survive reopening. | [310](frames/310.png) [434](frames/434.png) [450](frames/450.png) · [Steps](04-engineering.md) |
| [23 · Manufactured fit, yield and motion](../../product/PRD_AND_ADR.md#L411) | **Blocked** | The UI gave separated and overlapping blocks the same clashes. The engine distinguished static fit but its motion check passed the overlap. | [460](frames/460.png) [464](frames/464.png) [465](frames/465.png) · [Steps](04-engineering.md) |
| [24 · Five-process delivery and domain gate](../../product/PRD_AND_ADR.md#L423) | **Blocked** | The approval, model revision, quantity, BOM and actual files can disagree. None of three independent domain runs completed ADR-20 through ADR-24. | [353](frames/353.png) [444](frames/444.png) [552](frames/552.png) [589](frames/589.png) · [Steps](05-delivery.md) |

## Review path and release tests

1. [Project Hub, import and recovery](01-projects.md) covers asset resolution, new/open, save, branch, prompts, filtering, picking and navigation.
2. [Allocation and Octos](02-decisions.md) covers quantities, cost curves, process changes, prompts, review, undo, safety and the advisor failure.
3. [All five process stations](03-processes.md) covers FDM, CNC, SLA/MSLA, SLS/MJF, molding, the 50 plastics, animations, slicer controls and DFM files.
4. [Engineering](04-engineering.md) covers wall sizing, the dial, datum extraction, pins, clearance, yield, contact and movement.
5. [Delivery](05-delivery.md) covers signoff, drawings, assembly guides, packaging, the engine's gate definitions and virtual printing.
6. [Domain controls and windows](06-inputs.md) covers independent geometry, STEP/URDF/STL/3MF, the three-domain gate, clipping, keyboard and failure recovery.
7. [Startup and production dimensions](07-startup.md) covers all 23 startup options, engine readiness, scale boundaries, same-name caching and interactive controls.
8. [Release claims and verification](method.md) compares all eight reported hardening items with runtime behavior, documents test boundaries and gives the replay commands.

**Order of repair.** First prevent writes to unresolved projects and suppress approval or dispatch when data is missing, rejected, stale or still running. Next give one revision authority over every model, process, solver result and package. Then make the geometry, scale, fit and schema checks part of the release suite. Repeat all three domain journeys from a clean installation, reload the saved work, reopen every issued artifact independently and verify the exact approved hashes. Resolve the remaining intent, exploration and layout gaps before declaring ADR parity.

This is the **2026-12-25 Pacific** review of the supplied v3.0 binaries. The [older review](../README.md) addresses a different snapshot. The application, source and original project files were left unchanged.
