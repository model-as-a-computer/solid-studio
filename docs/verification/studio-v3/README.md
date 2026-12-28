# Solid Studio v3 · Verification after repairs

**Use the [JIT launcher](../../../README.md) to run the changes. Keep the three reference assemblies in review.** Studio now blocks their release and shows the evidence each one still needs. A revised beam and a compensated bore passed all eight local checks. Those two controls demonstrate successful validation and withdrawal of stale approval. They confer no production approval.

[五工艺对比](processes.html) · [中文功能走查](processes.html#tour/hub) · [Guided tour](index.html) · [Test index](index.html#tests) · [Release checks](index.html#release) · [本机验收](handoff.html) · [逐条核对 ADR](adr.html) · [交接说明](HANDOFF.zh-CN.md) · [22 review findings](REPAIRS.md) · [11 repair replays](regressions.html) · [All 65 MCP tools](mcp.html) · [Compare original and current screens](walkthrough.html) · [Browse the full index](index.md) · [Read the original review](../../review/studio-v3/README.md) · [Open the product decisions](../../product/PRD_AND_ADR.md)

The [file protection checks](mcp.html#fs_write/2) compare an isolated project and a second directory before and after 14 refused requests. See the [asset import](mcp.html#fs_import_asset/2), [nested Save As](mcp.html#project_save_as/1), [dangling link](mcp.html#fs_write/10) and the separate [damaged history](mcp.html#project_lifecycle_op/4) check. Only disposable test files were used.

[Engineering evidence](engineering.html) compares both cooling layouts for each of 38 grades. The 12 remaining entries show why a calculation was unavailable. Open [PC/ABS](engineering.html#materials/pc_abs) for the water controls. In **Robot meshes**, compare the [left wrist](engineering.html#mesh/left_wrist_pitch), [wrist roll](engineering.html#mesh/left_wrist_roll) and [closed finger](engineering.html#mesh/left_finger_a) before inspecting the assembly gate. Arrow keys move within the filtered results.

The [test index](index.html#tests) lists the name, suite and source line of every passing case. Choose a finding, filter by suite or search the source paths. Try [finding 9](index.html#tests/9) and search for `v24` to locate the original CalculiX timeout case.

Start with the [guided tour](index.html). Use the arrow keys to visit one representative capture for each task. Use the capture menu for the steps in that task. **Actions & results** opens the event record at the same frame. **Inspect controls** shows the visible widgets. The [numbered findings](index.html#review) link to the changed source and the [release table](index.html#release) lists every revision.

Two additional URDF replays test print selection. First, [select the CNC spacer](dispatch-one.html#blocked) when the package contains just one G-code file. Only [selecting the clip](dispatch-one.html#alpha) may queue that job. Then [add a second clip](dispatch.html#components) and use the FDM row twice to queue the two members in order. The 16 desktop screens cover two independent launches. The audit compares each job to the bytes in its ZIP and checks the [one-clip](dispatch-one/manifest.json) and [two-clip](dispatch/manifest.json) manifests. These revisions are separate from the 20 primary walkthrough inventories.

The [additional desktop replays](regressions.html) cover 11 issues reported after the original walkthrough. Select a variant to compare a file with a folder, interrupt a worker, inspect a saved branch or change the order quantity. The [tool viewer](mcp.html) lets you search by name or parameter and compare each response with its input. Filter by **With refusals** to see the rejected requests and the working alternatives.

The [input comparison](input-delta.csv) covers all 332 inputs in the previous report and the current verification inputs. The [pre-fix snapshot](input-history.json) has a narrower scope. Of the 177 prior files present in that backup, 23 had changed. Three additional files were absent from the old list. The other 155 prior files were outside the backup. The checker lists all changed, missing and added inputs in one pass and rebuilds the comparison from the preserved hashes.

The [offline viewer](walkthrough.html) has four tabs. Select a finding to compare the original desktop with the repaired one. Select a decision to see its scope and remaining gaps. Each scenario includes the screens, measured results and actions observed by the app. Launches show Studio's first requests and the resulting controls. The viewer reads local files and works without a server.

All [31 design comparisons](index.md#design-comparisons) link the reference art to the exact desktop step for that interaction. The [Chinese viewer](handoff.html#LD-01) lets you switch between them. Each decision in the main viewer includes the original text. Its verdict describes the specific tests and limits in the assessment. Layout, feature and hardware parity require separate evidence.

## Process quotations

Open **工艺报价** in the toolbar from any workspace stage. Select a part, choose a quantity or enter a positive integer up to one million. The dialog displays the unit price, batch total, tooling included in that total, difference per piece against the current allocation and the initial screen for each process. Use **复制报价表** to paste the five rows into a spreadsheet. Navigation and quantity changes here leave the active design alone. FDM and SLA can use confirmed consumption when available.

- Expand **估价依据** in the [offline comparison](processes.html#quote/200) for the selected material and price calculation. The [independent decimal check](quote_results.py) uses the dimensions, volume and area of this plate. It checks all 20 unit prices, batch amounts and tooling charges. The single-cavity tool is budgeted for 3,000 pieces per set. Tool life and hourly rates are planning assumptions. The prices shown come from the recorded trials.
- The [recorded dialog](walkthrough.html#run-quotes/2) and the [offline comparison](processes.html#quote/200) cover all four quantity presets. Tests also check 125 pieces, zero, resetting to the project batch, clipboard values, a compact 800 × 600 window and Esc.
- The [sample ZIP](process-samples.zip) contains six designs. [Eight Studio launches](quotations.json) open the unpacked files, including a plate at two STL scales and a return to millimetres. In [other designs](processes.html#design/1/0), pick an instance and select **查看桌面报价实录**. The [validator](quote_results.py) checks the selected mesh, dimensions, initial assignment and all five rows in each of 15 dialogs against a separate engine session. It also verifies the ZIP digest.
- The [assembly table](processes.html#part/robot/left_finger_a) and [CSV](process-members.csv) cover all 41 members of four assemblies at 200 pieces. Select **查看桌面报价实录** to see the actual dialog for that part. [Four additional desktop launches](quotations.json) check all 41 dialogs against a separate stdio session. The 205 rows distinguish 85 part estimates, 115 solid-stock comparisons on meshes that need repair and five withheld prices for a surface with no thickness. A [purchased member](processes.html#part/mixed/part_006) keeps its purchase while the dialog shows what making it might cost.
- A [separate launch](repriced.json) reopens the mixed assembly. It reads the [FDM usage](processes.html#part/mixed/part_001) and [SLA usage](processes.html#part/mixed/part_004) from the two saved proofs. [Decimal arithmetic](quote_reopen.py) independently reproduces ¥3.99 and ¥12.48 at 200 pieces and ¥3.14 and ¥9.83 at 5,000. These are modeled unit costs. The test checks both 200-piece values against the draft bill of materials, changes trial quantities and saves the project copy. All six confirmed decisions, purchase details, proofs and the engineering revision must survive.
- Cost and fit are independent. These estimates do not include redesign or machine changes. Confirm material, equipment, manufacturing constraints and supplier terms separately.

## Process availability in Adapt

Choose a part, then **3 Adapt → 工艺仿真 → 五工艺对比**. Every selected member can be studied under FDM, injection molding, CNC, SLA and SLS/MJF. A trial leaves the assignment and approval intact. Confirmation uses the current geometry, purchase status, confirmed process pool, pin, group and build limits. Allocation changes and automated suggestions still enforce those checks.

- Open the [five-process comparison](processes.html) for a 52 × 44 × 11 mm plate with a 16 mm bore. Compare the four recorded quantities and select a process. The quotation images use the selected batch. The separate process previews use 200 pieces. The CLI and an independent MCP session reproduce all five estimates. The [saved project](walkthrough.html#run-compare/9) retained the unapproved FDM assignment.
- [Select a design](processes.html#design/1/0) to rotate the actual imported triangles, isolate a part or click a different instance. All eight loads, 18 trials and 90 process rows come from one engine session. Each displayed mesh is checked against the geometry digest and bounds in the response. The audit distinguishes repeated 3MF names, URDF link placements, four STEP occurrences and parts called `m02` and `left_shoulder`. It also checks scale changes and rejects a stale member ID.
- [Open wrist and valid finger](walkthrough.html#run-wrist) checks all five studies, a section, stop, the quick preset on a closed part and a return to the wrist. An open mesh can have a separate rectangular stock estimate. Stock prices never enter the BOM, release or whole-assembly cost. Without usable thickness there is no price.
- [Locked pair](walkthrough.html#run-oversize) checks a 200 mm member with a 270 mm peer. Both FDM and SLA open for inspection. Unlocking restores the smaller member's independent eligibility. A locked group needs a common SLA placement. The saved assignments remain unchanged.
- [Purchase](processes.html#case/purchase) compares making a part on CNC while retaining the procurement decision. [Sealed powder sample](walkthrough.html#run-sealed) keeps the tray accessible while both confirmation buttons are disabled. The test clicks each by its measured center and checks the saved project.
- The [oversized FDM request](walkthrough.html#run-oversized) can be retried for diagnosis. The comparison and source remain accessible. Source-only resin and powder views suppress animation and approval.

## Follow-up findings

These checks extend the 58 historical cases. The original findings and frame numbers have been retained.

- **Project visibility.** The Hub counted every project directory but exposed only six rows. The original scenario created exactly six. The expanded sequence [saves a seventh project](walkthrough.html#run-hub/25), opens it from page two, handles an empty search, opens a [different branch by folder name](walkthrough.html#run-hub/31) and rechecks both pages at [800 px](walkthrough.html#run-hub/34). The same row index drives the label and open action. The tests also exercise 55 projects across ten pages and a page count that falls after a refresh.
- **Pasted paths.** Isolating the runner's home redirected paths beginning with a tilde to its temporary directory. Only explicit interactive input uses the launching user's home. The [Hub intake case](walkthrough.html#run-hub/5) uses a stand-in directory for that home.
- **Panel width.** The workbench now uses a 308 px left panel and a 336 px Octos panel at normal desktop widths. Below 1,028 px the right panel can shrink to 332 px. At 1,024 px the 692 px stage remains available. The [resize run](walkthrough.html#run-compact) checks painted button bounds and the chart.
- **Slice identity and recall.** Each FDM and SLA worker now hashes the exact buffer it decodes. The preset comparison shares one checked snapshot in the background. The most recent eight previews share a budget of three million moves. When a ninth profile arrives, the cache retains recently recalled paths that still fit. The active preview can also display a stream too large for the cache.

## What changed

| Area | Evidence from the updated desktop |
|---|---|
| Open, save and recover | [Source revisions](walkthrough.html#SS-01) are checked before restore. Missing dependencies block import. [Save](walkthrough.html#SS-05) waits for the engine and keeps unsaved edits on failure. [Save As](walkthrough.html#SS-08) creates a new identity. [Discard](walkthrough.html#SS-06) returns to the saved state. The older robot projects open through a [migration review](walkthrough.html#run-migration). |
| Geometry and selection | The [intake controls](walkthrough.html#run-intake) keep 40 separate bodies, distinguish changed geometry at the same path, and require a scale decision for ambiguous STL. Selecting a STEP child now limits editing and delivery to that body. A missing URDF visual [blocks even a requested export](walkthrough.html#D14). |
| Intent and allocation | [Constraints and pins](walkthrough.html#run-surface) follow a face and revision. [Commands](walkthrough.html#run-prompts) distinguish proposals, questions and prohibitions. Repricing preserves [row identities](walkthrough.html#run-rows). [Locked groups](walkthrough.html#run-group), exclusion, load and cost limits constrain the candidate plans. |
| Engineering | The application binds results to the model, part, material, settings and current load. [Strength and deflection](walkthrough.html#D04) have separate limits. [Wall, Datum and Fit](walkthrough.html#SS-27) route to the selected operation for all five process families. [Playback](walkthrough.html#E13) pauses at an initial penetration and [checks between joint positions](walkthrough.html#run-motion_joint). |
| Process-specific output | [Filament](walkthrough.html#SS-57) dimensions and decoded paths are checked against the approved part. [CNC](walkthrough.html#SS-21) preserves the corner choice and separates cutter, holder and access limits. [Powder](walkthrough.html#SS-23) retains material and placement. [Mold edits](walkthrough.html#SS-24) change geometry. [Resin](walkthrough.html#SS-43) compares each mask with the slice stack. |
| Handoff | [Publishing](walkthrough.html#SS-35) checks the staged inventory and recorded revision. [Drawings and assembly guides](walkthrough.html#SS-44) use the selected members. Edits [withdraw stale receipts](walkthrough.html#SS-36). The [virtual queue](walkthrough.html#SS-46) verifies the files, profile and bed and preserves rejection states. |
| Startup | The initial model load precedes requests. The optimizer received [5,000 on startup](walkthrough.html#D05) and [5,000 on repeat](walkthrough.html#E05). [Missing](walkthrough.html#D20) or [ambiguous](walkthrough.html#D21) selectors cannot place an annotation on the default part. Repeated STEP instances [show distinct IDs](walkthrough.html#D29). A [truncated STEP](walkthrough.html#D30) and an [ambiguous selection](walkthrough.html#D28) give different errors. Unsupported process names, malformed quantities and non-finite inputs stop the command. |

## How to interpret the verdicts

The [58-item trace](trace.csv) includes an implementation path and reproduction evidence for each original finding. **56 verified** means the reported failure was corrected within the recorded controls. **SS-43 is contained.** An independent reader compares all 240 exposure masks at 7680 × 4320 with the indexed layers. The review CTB remains ineligible for machine dispatch. A commercial slicer and a physical printer have not confirmed compatibility. **SS-48 is partial.** Both STEP callers passed the same four-body preflight with an isolated home and OCCT 8.0.2. This Mac already had the JIT runner and converter. A clean operating system installation remains untested.

The [line-by-line review](adr.html) matches all 100 numbered items and subitems in the decision sections to 225 distinct desktop captures. Its 326 control links select the relevant widget on each screen. The frames and control IDs in each CSV row are paired in order. The [assessment table](clauses.csv) records 14 items directly demonstrated, 57 with limited coverage, 10 concrete differences, 9 revised by later decisions and 10 needing additional evidence. A capture locates an action. File contents and calculations require the associated receipts or tests. For example, the [default viewport](adr.html#L129) occupies 78.6% of the window width and 51.2% of the area. The previous width check alone did not establish 68% area coverage.

The offline browser test also checks the [ADR-01 background](adr.html#L127). It reads the viewport rectangle from each of three control trees, decodes the corresponding PNG and counts exact RGB matches within that rectangle. The default view, both docks open and the expanded canvas each use `#25262b` for over half of their viewport pixels. None of the five specified colors occurs there. The viewport pass clears to a single color in `studio/src/viewport3d.rs`. This comparison applies to the captured renderings. Display calibration and the appearance of every widget were outside the test.

Each delivery screenshot is matched to its manifest using the 16-digit hexadecimal prefix displayed by Studio. The checker requires a unique match and compares all eight gate indicators, the release status, the failed gate IDs and the fit estimate against that revision. The [before and after comparison](adr.html#L433) shows how the two interface changes affect delivery. In [the bracket study](adr.html#L415), 88.1% is an earlier preview before switching to powder. The two issued drafts record 956 and 994 passes out of 1,000 respectively.

The [release panel](handoff.html#gateDetails) can show all eight checks for each of the 20 manifests. Select the passed count for a case, or pick an earlier revision. Each check shows the original fields. An absent displacement, a skipped trial and a predicted limit violation have separate labels. The browser test compares all 160 records with their original manifests.

The [24-decision assessment](decisions.csv) is broader. Six decisions have direct verification of their core workflows. This does not establish a complete match to every detail of those designs. Fourteen have a working subset with explicit bounds. Four remain partial. The [implementation map](index.md#implementation-and-regression-tests) connects the 24 decisions to 65 distinct function references and 51 distinct passing tests. Each code link gives the file and line in this snapshot. The viewer shows the test name and JIT suite. The evidence checker rejects missing or ambiguous functions, tests absent from the run and incomplete coverage of the decision list. The [input table](implementation.csv) also records a Chinese assessment of each decision’s limits. A test verifies its assertions only.

| Decision | Outstanding evidence |
|---|---|
| [ADR-13](walkthrough.html#ADR-13) | The recorded M02 study, surface estimates and geometry comparison are reproducible. The reference has topology and alignment discrepancies. A compatible OpenFOAM installation was unavailable for a new volume calculation. |
| [ADR-14](walkthrough.html#ADR-14) | Virtual dispatch, refusal and playback were tested. No printer, LAN session or camera feed was used. |
| [ADR-19](walkthrough.html#ADR-19) | The local cooling and deformation calculations have independent numerical checks. Five coolant boundary cases now have an energy check. Instrumented tool and material calibration and a native coupled cooling run remain open. |
| [ADR-24](walkthrough.html#ADR-24) | Desktop and package checks found unresolved geometry, motion and process issues on the reference assemblies. Manufacturing review, vendor acceptance and machine operation are outstanding. |

## Release decisions

The [release table](index.html#release) links every check to its recorded measurements. Choose a check mark or dash, then select another gate or expand **Original gate record**. Compare the bracket [before](index.html#release/mechanical/10/G4) and [after](index.html#release/mechanical/21/G4) the fit adjustments. Switch to [G5](index.html#release/mechanical/21/G5) for the member with the structural risk. See the [enclosure contact](index.html#release/electronics/20/G4), [robot solids](index.html#release/robot/9/G5) and [mixed assembly resin part](index.html#release/mixed/18/G5) for other reasons an assembly can remain open.

The gate sequence checks cost and BOM closure, decisions, interfaces, fit and motion, engineering evidence, the assembly guide, individual files and the package inventory. A passing test can be a verified refusal. The [index](index.md#package-results) lists gate IDs, file counts and local estimates.

| Fixture | Gates | Why the result matters |
|---|---:|---|
| [Adora Nano](walkthrough.html#run-robot) | 3/8 | Studio retained 30 links, 29 joints and 28 visual members for inspection. The [mesh comparison](mesh-audit.json) found only four closed solids. Motion and fabrication cannot be approved on this geometry. |
| [Electronics enclosure](walkthrough.html#run-electronics) | 6/8 → 7/8 | The 0.12 mm interface change cleared G3 on the reopened project. The square hooks still require 0.90 mm of flex without an entry ramp. The fit model reported 0 successful samples in 1,000, contact between part_001 and part_003, and 1.42 mm estimated drift against the 0.50 mm limit. G4 stays open. |
| [Mechanical bracket](walkthrough.html#run-mechanical) | 5/8 → 6/8 | The two 0.05 mm adjustments retained the 22 mm bore and raised the estimated fit count from 956 to 994 in 1,000. Estimated drift was 1.39 mm against the 0.50 mm limit. Fit and the structural check for bearing_part_03 remain open. |
| [Five routes and a purchase](walkthrough.html#run-mixed) | 6/8 | The 29-file draft tests routing, inventory and purchasing. G4 and G5 remain open. |
| [Beam](walkthrough.html#run-load) | 8/8 | The [overlapping load](adr.html#L392) was rejected. The operator rotated the beam and selected its free end. A 5.4 mm redesign at 4.905 N reported a 3.97 safety factor and 1.807 mm displacement under its 2.00 mm limit. An input change withdrew the receipt. |
| [Bore](walkthrough.html#run-fdm) | 8/8 | The local filament control reached the virtual queue. The decoded job had 60 layers and 435,831 moves. The reported material and time are estimates. |

All fit sample counts are simulated. The fixture edits happened on temporary copies. The project inputs were verified in place. The old executables and earlier output are preserved in a separate, checksum-verified local archive.

## FDM preview states

The [wrist replay](walkthrough.html#run-wrist) opens the 5,000-unit Adora assembly at `left_wrist_pitch`. The solid check reported 9,991 unpaired or inconsistently used edges on the engine grid. The desktop kept the explanation visible when the second dock opened, offered a section through the original wrist and wrote no wrist toolpath. The move counter and path controls appeared only when a preview was available.

The [right shoulder](walkthrough.html#run-wrist/2) also failed the closure check with 839 suspect edges. A separate [wrist roll selection](walkthrough.html#run-wrist/20) caught a precision difference. The old desktop counted 7,546 suspect edges on each wrist roll after single-precision storage. The engine counted 7,543 before storage. Both importers now evaluate transformed vertices at their original precision and reject loss of closure during packing. Studio also compares the edge count, printable volume, triangle order and winding with the engine. The independent [28-part audit](mesh-audit.json) reconstructs world coordinates from the URDF, compares each mesh digest with the issue, then repeats the edge calculation on the packed mesh. For the wrist pitch, the 9,991 suspect edges at import comprise 18 zero-length singletons, 161 edges used more than twice and 9,812 same-direction pairs. On the stored mesh those counts are 18, 159 and 9,814. The 18 zero-length edges alone cannot establish 18 holes.

The same replay explicitly switched to `left_finger_a`, stopped a running preview, selected the enabled quick preset on the finger and measured all three profiles. All three path streams in the walkthrough must match the independent timing runs byte for byte. The check also rejects a cached path for either invalid wrist. The quick preview contained 86 layers and 45,380 moves at 0.28 mm. Playback advanced and stopped on a switch to a second invalid mesh. Returning to the finger restored the cached preview. The [build volume replay](walkthrough.html#run-oversized) kept the 300 mm input and 256 mm limit visible after a retry. Neither replay issued a manufacturing package.

The [fine preview](walkthrough.html#run-wrist/18) uses the stored Z coordinate for every layer. Layer 146 of 221 sits at 12.16 mm. Multiplying the layer number by 0.16 mm would misplace the model because interim support levels have different spacing. A [second capture](walkthrough.html#run-wrist/19) hides just the outline while retaining that layer. The test checks pixel changes in the viewport and decodes the underlying toolpath.

The [paired timing measurements](fdm-timing.json) track the first ready event and completion of all three presets in independent JIT sessions on the same machine. The clock starts at the explicit choice of the closed finger, after the engine handshake. Input loading, JIT startup and the blocked wrist are excluded. Each run times the first frame separately. It also records the initial refusal and the engine handshake relative to detection of the fresh Studio log, which the capture driver creates just before launching the app. These intervals overlap. The 10 ms polling interval limits interpretation of very short cache recalls. The offline checker recomputes each click interval from the stored events. Serial execution uses one planning thread. The default budget allows four, subject to available cores. All three path files must remain byte-identical across runs. The [offline report](handoff.html#fdm) shows the medians and individual measurements. Machine load and geometry affect elapsed time.

## Two toolpath failures replayed

The [original 200 mm bar](../../review/studio-v3/07-startup.md) produced a 109.58 mm extrusion span. In the [replay](walkthrough.html#SS-57), explicitly selecting FDM produced 199.58 mm over 20 layers, ending at 4.00 mm. The difference from the input width is one 0.42 mm line. The Hub and command-line controls agree on both G-code and preview hashes. Of the five bars, Studio suggested FDM for the two shortest and molding for the other three. The [table](index.md#toolpath-measurements) reports those choices separately from explicit filament results. The five bar controls remain drafts.

For the [same-name failure](walkthrough.html#SS-58), the app loaded the 2 mm thick part, then the 18 mm thick part without opening a preview in between. The output now changes from 10 layers to 90 layers. A fresh workspace gave exactly the same second program and bead stream. The first stayed in draft and the second passed eight local checks.

## What was tested

- The [widget inspector](layout.html) shows measured rectangles directly on 753 walkthrough, 40 startup, 33 dimension and 6 Metal screenshots. Search by control ID or filename, select an element in the image and return to its test step. Before discarding free-form text the collector checks each visible control for local home and temporary path prefixes. The [widget bounds](layout.json) cover every recorded desktop screen in those four groups. Labels in the [rejected enclosure alternatives](walkthrough.html#run-electronics/1) and [CNC inspection](walkthrough.html#run-milling/2) wrap. Long engineering feedback scrolls with the conversation. [Comparison arrows](walkthrough.html#run-trade/9), the [archive query](walkthrough.html#run-study/2) and playback segments are checked against their visible dimensions. The audit checks rectangles reported by Makepad. It cannot infer every glyph position or occlusion. The geometry record omits typed text and machine paths. It retains selected fixture messages, the on-screen revision prefix and the published gate and yield labels.
- The [full run](summary.json) launched the actual Makepad desktop, local JIT engine and background workers in isolated workspaces. It covers 55 scenarios, 70 script runs from 66 files, 753 captures and 20 package inventories. The [coverage table](coverage.json) matches 256 original controls and observes 444 button IDs and 26 edited fields. It follows the Makepad widget definitions to include the five process tabs and counts actions recorded across the runs. Coverage of a widget does not imply every combination of parameters was tried.
- The collector rechecked byte counts and hashes for 403 files in [20 original manifests](index.md#all-package-manifests). Select a package in [ADR-24](walkthrough.html#ADR-24) to read its exact gate records. Select the score to see the first desktop capture after publication. Five packages passed their local checks. The remaining fifteen were drafts. A change to the approved design or job can withdraw a local pass.
- The [launch audit](startup.json) started 34 fresh applications and captured 40 additional screens. It replays the original 16 launch argument lists, adds 14 controls and repeats four cases after initialization. It forwards JSON-RPC input to the actual worker and records selected request fields, visible labels and draft gates. The invalid URDF never reaches Ship, so the E14 repeat verifies absence of the export button. In E16 the driver resolves the disabled dispatch button by ID in the current window, clicks its physical center and checks both surrounding frames and the absence of any dispatch request. An earlier run aimed at coordinates from D16 and missed after a 15.5 px layout shift. That run was rejected and excluded from the results.
- The [toolpath audit](index.md#toolpath-measurements) repeated ten original launches and added eight explicit filament controls. Its 33 screens are available in [SS-57](walkthrough.html#SS-57) and [SS-58](walkthrough.html#SS-58). The [measurements](dimensions.json) include input and program hashes, the layer counts and the actual extrusion spans. Each program was compared with its embedded 3MF copy. The audit checked all 540 layers across 14 filament jobs against the SBD1 previews. Four runs chose molding and produced no G-code. The collector also compares the absolute plate coordinates in the 3MF, SBD1 preview and G-code.
- The [Metal run](metal.json) repeated folder intake, save and reopen on the hidden macOS backend. Six 2880 × 1796 captures show two bodies at 10 mm per unit and a reopened 5,000-unit project. It supplements the primary headless run.
- The [material audit](materials.json) exercised the catalog through MCP. On a 160 × 80 × 4 mm plate, 38 grades supported straight and conformal cooling. The other 12 explicitly lacked injection data. The 76 displacement comparisons against CalculiX covered 58,140 node results. The maximum vector difference was below 0.00000152 mm. Each comparison used the same C3D8I grid, stiffness fractions, constraints and equivalent loads. Physical accuracy still requires measured parts and a mesh convergence study.
- The material controls also compare two layouts at five inlet temperature and flow settings for PC/ABS. At 22 °C and 6 L/min, the straight and conformal calculations give 28.62 s and 26.57 s. At 1 L/min they give 37.82 s and 41.06 s. The ranking reverses. The audit recomputes heat from the observed water temperatures and checks input continuity, pressure range and flow regime. Its 174 MCP requests include four invalid or unsupported controls. These are model responses awaiting measured calibration.
- The [M02 comparison](walkthrough.html#run-study) separates archived solver fields, surface estimates and direct measurements from reference documents. The source topology had 188 non-manifold edges, 6,332 winding conflicts and 18 repeated faces. The archive is useful for comparison and cannot qualify a new part.
- The [repair evidence](regressions.json) records another 20 fresh launches and 57 screens. The [MCP session](mcp.json) covers 192 calls, one or more successful responses for each of the 65 tools and 24 expected refusals. The [replay checks](mcp_results.py) compare the virtual job with the exact bore receipt, including the manifest hash, revision, G-code digest and 60 completed layers.
- The [test list](tests.json) identifies each of the 372 JIT tests by suite and names all 16 separate Python tests. The launcher ran all 14 Rust targets. The original CalculiX timeout case, `v24_adapt_scope_toggle_and_ship_manifest_and_printer_queue`, remains in the suite. [Source digests](sources.json) compare the checkout with the kept test, desktop, launch, dimension and Metal sessions. Material and timing sweeps include their own runner and snapshot hashes. The collector checks the canonical manifest against the actual JIT overlay and rejects unverified additions. [Preserved file digests](preserved.json) check the reviewed projects, binaries and original output references. [Evidence checksums](checksums.json) cover the reports. [Frame digests](captures.json), the launch and dimension traces and the Metal record cover the PNGs.
- Cases use local fixture data. Measured quantities, paired screenshots and release outcomes are repeatable checks. Revision identifiers, absolute temporary paths, asynchronous event counts, rendered pixels and wall times may differ on another run.

## Reproduction and transfer boundaries

The [target inventory](target-audit.json) describes an earlier read-only M3 comparison. The [path table](pending-files.csv) maps today's paths to that historical observation. A new path can be unexamined. This run made no connection to the target and performed no native build or deployment. There is no current M3 approval. Preparing a deployment comparison requires a fresh inventory and a separate rehearsal of the exact source layout.

The [handoff guide](HANDOFF.zh-CN.md) covers one local evidence archive. It contains this source snapshot, the original evidence, the current screens, receipts and offline verification tools. The original binaries and previous release candidates are held separately. Historical binary digests never determine which executable a developer may update.

## Verify the saved evidence

Run from the repository root. These commands check the historical evidence separately from the current source and results. They do not launch a desktop.

```sh
python3 -B docs/review/studio-v3/verify.py --evidence-only
python3 -B tools/review_evidence.py --check
```

The [Chinese walkthrough](processes.html#tour/hub) covers the same 55 scenes. Browse by stage, search for a part or gate, or jump directly to [the process study](processes.html#tour/compare), [the mixed STEP](processes.html#tour/mixed) and [the Adora assembly](processes.html#tour/robot). A self-contained HTML copy includes the selected screens, process records, interactive meshes and the sample ZIP. It leaves the full event stream, widget locations and receipts in the evidence folder. To create a copy, supply a new output path outside that folder.

~~~sh
python3 -B docs/verification/studio-v3/portable.py ./Solid-Studio.zh-CN.html
~~~

For the offline report UI, run `node docs/verification/studio-v3/check_viewer.cjs` and `node docs/verification/studio-v3/check_portable.cjs ./Solid-Studio.zh-CN.html` with Playwright and a matching browser installed. The default is Chromium. Set `PLAYWRIGHT_BROWSER=webkit` or `PLAYWRIGHT_BROWSER=firefox` to repeat the same checks in those engines. `PLAYWRIGHT_MODULE` selects an existing Playwright installation. `CHROMIUM_EXECUTABLE` can point to an installed Chrome browser. The check opens the report from disk with external requests blocked, decodes every linked comparison and scenario image, checks links and exercises navigation and small windows.

## Repeat the real application run

Use the [launcher prerequisites](../../../README.md#local-dependencies) and an existing Relax installation. The recorded host was an Apple Silicon Mac. Full reproduction also used Python 3 with NumPy and PyMuPDF, macOS `sips`, CalculiX, OCCT and DRAWEXE. Each application and worker has a private project root. Metal uses a hidden AppKit window. No release executable needs rebuilding.

Run the desktop audits one at a time and reserve a quiet interval for the timing comparison. During overlapping runs on this Mac, a dependency helper received signal 9 at worker startup. Several early captures reached the application's quit message before the driver timed out during Relax teardown. The driver now allows 90 additional seconds only after Studio has reported the end of its event loop. It still requires a successful child exit. The driver reported each failure. None of those attempts contributed captures to the report. For a retry, use a new output directory and repeat the entire affected audit with the same exit checks. A folder of screenshots alone cannot establish a successful run.

One rejected E16 attempt used the D16 layout to target a disabled dispatch button. A wrapped title moved its centre by about 16 px. The [startup driver](startup_audit.py) now asks for that control in the current window. It verifies that the button is disabled, clicks its centre and checks the bounds, dispatch status and engine requests after the click. All 34 startup cases were repeated.

The migration scenarios use private copies of the three supplied projects from `projects/`. Keep the original fixture library and inspection assets available for a new run. The evidence archive omits those user projects. Saved evidence can be verified offline without them.

Set `ROBOT_DIR` to the folder containing the original Adora Nano URDF with its matching assets. The URDF SHA-256 in these runs was `03df21286b1dd493be2c7efd55ce604824d82d79beefbca39ed4e5d69bd89f10`. The example below uses the sibling checkout on this workstation. Retain the private sessions until the report is collected. Their locations are printed at the top of the logs.

```sh
export ROBOT_DIR="$PWD/../dorobot/aisle-studio/data/adora_nano"
run=$(mktemp -d)
python3 -B tools/solid-jit.py --offline --strict --check --keep > "$run/check.log" 2>&1
python3 -B tools/solid-jit.py --offline --strict --test all --robot "$ROBOT_DIR" --keep > "$run/tests.log" 2>&1
python3 -B tools/solid-jit.py --offline --strict --walkthrough "$run/walk" --robot "$ROBOT_DIR" --keep > "$run/walk.log" 2>&1
python3 -B tools/solid-jit.py --offline --strict --robot "$ROBOT_DIR" --metal --walkthrough "$run/metal" --filter folder --keep > "$run/metal.log" 2>&1
python3 -B docs/verification/studio-v3/startup_audit.py "$run/startup" --keep > "$run/startup.log" 2>&1
python3 -B docs/verification/studio-v3/dimension_audit.py "$run/dimensions" --keep > "$run/dimensions.log" 2>&1
python3 -B docs/verification/studio-v3/material_audit.py "$run/materials.json"
python3 -B docs/verification/studio-v3/regression_audit.py "$run/regressions"
python3 -B docs/verification/studio-v3/dispatch_audit.py "$run/dispatch"
python3 -B docs/verification/studio-v3/mcp_audit.py "$run/walk.log" "$run/mcp.json"
python3 -B docs/verification/studio-v3/quote_audit.py "$run/walk.log" "$run/mcp.json" "$run/quotations"
python3 -B docs/verification/studio-v3/quote_reopen.py "$run/walk.log" "$run/repriced"
python3 -B docs/verification/studio-v3/fdm_timing.py "$ROBOT_DIR" "$run/timing.json" --pairs 4
```

For a smaller check, run a single [scenario](index.md#walkthrough-by-task) or a few launch cases in a new directory. The following checks exercise receipt withdrawal, a missing part, an ambiguous selection, a valid note and a rejected dispatch.

```sh
small=$(mktemp -d)
python3 -B tools/solid-jit.py --offline --walkthrough "$small/walk" --filter load
python3 -B docs/verification/studio-v3/startup_audit.py "$small/startup" --only D20 D21 D24 E16
```

The collector stages a complete report, validates it and replaces the generated outputs. It checks old media against their recorded hashes before swapping the directories, so a new revision cannot inherit stale package receipts. Use it only with the full runs above. The original [review](../../review/studio-v3/README.md) stays separate.

```sh
python3 -B tools/review_evidence.py \
  --check-log "$run/check.log" --captures "$run/walk" --walk-log "$run/walk.log" --tests "$run/tests.log" \
  --metal-log "$run/metal.log" --metal-captures "$run/metal" \
  --startup-log "$run/startup.log" --startup-captures "$run/startup" \
  --dimensions-log "$run/dimensions.log" --dimensions-captures "$run/dimensions" \
  --mcp "$run/mcp.json" --quotations "$run/quotations" --repriced "$run/repriced" --regressions "$run/regressions" --dispatch "$run/dispatch" \
  --materials "$run/materials.json" --timing "$run/timing.json"
python3 -B tools/review_evidence.py --check
```

To create an offline ZIP after those checks, use a new destination. The packer verifies the staged ZIP before publishing the folder. The extractor's `verify.py` checks the included files. Compare the outer checksum with a trusted copy before running scripts from any transferred package.

~~~sh
python3 -B tools/prepare_handoff.py --evidence-only "$run/offline"
~~~
