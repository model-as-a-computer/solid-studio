# Solid Studio review and repair record

The review covered the local Makepad desktop, stdio engineering server, command line, solver adapters and verification tools. **Run this revision through Relax JIT. Keep the reference assemblies in review.** A passing test can mean that a dangerous edit, unsupported calculation or incomplete delivery was refused.

[Five-process comparison](processes.html) · [Guided tour](index.html) · [Desktop walkthrough](walkthrough.html) · [11 issue replays](regressions.html) · [65 MCP tools](mcp.html) · [Control inspector](layout.html) · [Test index](index.html#tests) · [Raw test results](tests.json) · [Source digests](sources.json) · [Original review](../../review/studio-v3/README.md)

## Where to start

- [Inspect a five-process quotation](processes.html#quote/200) and [replay the dialog](walkthrough.html#run-quotes). The [shared estimate](../../../studio/src/state/quotation.rs) feeds both the quotation and Adapt views. The [desktop assertions](../../../tools/verify_controls.py) check included tooling, quantities, copied values and independent part selection. Compare [a usable finger](processes.html#part/robot/left_finger_a), [a wrist needing repair](processes.html#part/robot/left_wrist_roll) and [a flat display surface](processes.html#part/robot/screen_surface).

- Open [the two-body comparison](regressions.html#lot). Compare the folder with **Direct file**. Both inputs preserve Base and Arm. Each draft reports G3 and G4 open. The [truncated copy](regressions.html#missing) cannot silently drop Arm.
- Select [a successful job](walkthrough.html#run-fdm) and [its accepted request](mcp.html#printer_dispatch_job). Select the other two calls to inspect the missing receipt and profile mismatch. Compare the completed job with [the active plate](mcp.html#printer_control_status/4). The printer is virtual.
- Compare the [project history](mcp.html#project_save/2) with [its independent branch](mcp.html#project_save_as). The second save preserves the first snapshot. A new identity requires new approval. The [desktop branch](regressions.html#branch) likewise starts without an issued receipt.
- Check the [confirmed FDM](processes.html#part/mixed/part_001) and [resin](processes.html#part/mixed/part_004) prices before and after changing the trial quantity. The [reopen check](quote_reopen.py) recomputes both values from the recorded material usage and printing parameters and checks the stored 200-piece costs against the corresponding mixed-assembly receipt.
- Inspect the [mixed assembly](walkthrough.html#run-mixed) for all five processes and a purchase. Individual files can be valid while the assembly fails fit or engineering checks. The [inventory](index.md#all-package-manifests) lists every revision.

## The 22 review findings

Numbers correspond to the supplied review. Each entry describes the change, how to check it and any important boundary on the result.

### 1. Protected project files

[File operations](../../../engine/crates/solid-project/src/files.rs) check the normalized first component without ASCII case distinctions. Protected files include the manifest, chat, UI settings and save marker. Protected directories include the audit log, snapshots, trash and issued output. Managed files use dedicated operations. [Recovery tests](../../../engine/crates/solid-project/src/recovery_tests.rs) and [eight live refusals](mcp.html#fs_write/2) cover aliases and refusal without overwriting data.

### 2. MCP file and network access

The [dispatcher policy](../../../engine/crates/solid-cli/src/mcp/access.rs) checks absolute paths, configured roots, document grants, nested arguments, referenced assets, embedded graphs and output destinations before execution. File import requires a permitted source. A release has its own staging location. [Printer dispatch](../../../engine/crates/solid-deliver/src/printer_dispatch.rs) ignores legacy endpoint addresses without DNS or TCP access. Compare an [allowed import](mcp.html#fs_import_asset/1) with [the file outside the workspace](mcp.html#fs_import_asset/2). The [output request](mcp.html#deliver_export_pack/2) and [project listing](mcp.html#project_lifecycle_op/1) in the unapproved directory were also refused.

Operate a dedicated workspace for a trusted local client. These are application checks under the operator's account. A hostile process concurrently replacing directory entries, a shared network filesystem and remote identities were outside the tests. Hashes alone cannot establish who approved a revision.

### 3. Dangling links

The [path resolver](../../../engine/crates/solid-project/src/sandbox.rs) delegates checks to [shared storage](../../../engine/crates/solid-domain/src/storage.rs). It rejects links along project paths, including [broken links](mcp.html#fs_write/10), and never substitutes an empty target after a read error. There are additional checks for special entries and multiply linked files. The launcher copies only regular project trees.

### 4. Save As and recursive copies

[Lifecycle operations](../../../engine/crates/solid-project/src/lifecycle_op.rs) use the [project manager](../../../engine/crates/solid-project/src/lifecycle.rs) and [branch copier](../../../engine/crates/solid-project/src/workspace.rs). A destination must be vacant and separate. The [nested branch](mcp.html#project_save_as/1) was refused. Copies exclude trash and old shipping data. The Adora template writes a fresh gate record with an empty list, a false result and no last delivery. The [MCP replay](mcp_audit.py) compares it with the source. The original approval stays with the original project.

### 5. Compressed inputs

[3MF intake](../../../engine/crates/solid-ingest/src/three_mf.rs) bounds actual decompressed XML to 128 MiB per model and 256 MiB in aggregate. Before expanding the build it checks cycles, depth, instance and triangle budgets. [Workbook intake](../../../engine/crates/solid-ingest/src/references/workbook.rs) reads bounded streams and limits the combined decompressed input. The [Fab adapter](../../../shared/solid-fab/src/lib.rs) preflights plate archives before playback. Oversized and malformed fixtures fail closed.

### 6. Ray traversal

[MeshBvh](../../../engine/crates/solid-moldflow/src/bvh_undercut.rs) tests a parallel ray against the closed slab on that axis. Both query modes traverse a flattened tree with a recorded successor for each subtree. There is no fixed-depth stack. `closed_slabs_match_brute_force_at_min_max_and_finite_range` checks both boundaries and finite ranges.

### 7. Powder removal

The [powder screen](../../../engine/crates/solid-moldflow/src/powder.rs) now stores [connected runs of voxels](../../../engine/crates/solid-moldflow/src/powder_spans.rs). A 340 mm cube can retain a 0.5 mm pitch. Tests compare the sparse and dense results and exercise a full bed with cavities. The screen still has a complexity budget. A part with [trapped powder](walkthrough.html#run-sealed) stays in review.

### 8. OpenFOAM scope

The review offered two remedies. This revision documents and exposes the model actually run. The [OpenFOAM case](../../../engine/crates/solid-moldflow/src/openfoam.rs) uses constant viscosity and density. The [function object](../../../engine/native/openfoam_crosswlf_tait/solidCrossWLFTait.C) computes Cross-WLF and Tait diagnostics at write times. Those values do not enter the transport equations. The [M02 replay](mcp.html#moldflow_solve_native_3d) ran the preview path. A coupled constitutive model and a new three-dimensional solve remain open.

### 9. Warpage and CalculiX

[Warpage](../../../engine/crates/solid-moldflow/src/warpage_fea.rs) uses incompatible-mode C3D8I elements. The [grid](../../../engine/crates/solid-moldflow/src/hex_grid.rs) allows four or more cells on the short axis, refines cooling over the same cells and limits the structural grid to 1,728 cells. The 160 × 80 × 4 mm control uses 16 × 8 × 4 cells and 765 nodes. The [CalculiX adapter](../../../engine/crates/solid-moldflow/src/calculix.rs) uses a 120-second default timeout. `SOLID_CCX_TIMEOUT_SECS` accepts 1 to 3,600.

The [CalculiX and warpage tests](index.html#tests/9) include the original failing case. The test `v24_adapt_scope_toggle_and_ship_manifest_and_printer_queue` passed with the solver enabled. The [material sweep](engineering.html#materials/pc_abs) compared 76 solves and 58,140 node results. Maximum vector difference was below 0.00000152 mm. This measures the consistency of the discrete equations. Mesh convergence, constitutive parameters and actual warpage still need separate measurements.

### 10. Geometry readback

[DFM verification](../../../shared/solid-geometry/src/dfm.rs) measures draft from face normals, unwraps circular samples at the angular discontinuity and checks contact between shells. [STEP readback](../../../shared/solid-geometry/src/step.rs) tolerates a flipped diagonal on a tilted plane while retaining real creases. [Bore changes](../../../shared/solid-geometry/src/allowance.rs) follow the connected rim and check nearby faces and locked zones. Tests include a rotated draft, an arc crossing the negative axis, a tilted patch and a second feature at the same radius.

### 11. Material data, cost and physical assumptions

- [Material records and aliases](../../../engine/crates/solid-domain/src/materials.rs) supply the grade data used in cooling, flow and strength. PA66-GF30 now resolves to one grade. The [50-entry catalog](mcp.html#mold_material_library) distinguishes missing injection data. Family-based Tait estimates remain a screening input.
- [Pricing](../../../engine/crates/solid-domain/src/pricing.rs) supplies component estimates and volume adjustments. [Planning tests](../../../studio/src/regression/planning.rs) compare strategy prices with the actual rollup at discount boundaries. A preliminary geometric quote and a later estimate based on measured slicer use can legitimately differ. [Procurement](../../../studio/src/state/sourcing.rs) requires a deliberate decision, specification and price. A small part can still be made.
- [Member checks](../../../engine/crates/solid-moldflow/src/member.rs) enforce SLA capacity and report machining checks independently of structural failures. The [orientation comparison](../../../engine/crates/solid-dfm-tco/src/orientation.rs) calls the [mask slicer](../../../engine/crates/solid-moldflow/src/sla_slicer.rs). It reports the observed support, drainage, material use and excluded poses. The [oversized resin plate](regressions.html#resinfit) cannot be selected for that machine.
- [Demolding](../../../engine/crates/solid-moldflow/src/pull.rs) uses area-weighted ray samples. [Snap-fit](../../../engine/crates/solid-moldflow/src/snap.rs) uses measured profiles, checks additional bodies and supports retriangulated tabs and several pairs. Unsupported geometry needs manual review. The [traction models](../../../engine/crates/solid-moldflow/src/mechanics/traction.rs) distribute loads by scenario. Their static equivalents do not perform transient drop or fatigue studies.
- [Blank defaults](../../../engine/crates/solid-domain/src/design.rs) leave servo choice, fixed reach, locked zones and example approvals empty. [Adora constraints, example brief and anchors](../../../engine/crates/solid-domain/src/adora_reference.rs) are created only for named examples. [One-session replays](processes.html#design/4/1) verify that matching names, unit changes and repeated instances use the imported mesh. The original seven reference CLI workflows and M02 archive still describe those specific examples.
- The [Adora reference model](../../../engine/crates/solid-physics/src/adora_reference.rs) and [example ledger](../../../engine/crates/solid-dfm-tco/src/adora_reference.rs) are isolated. Their reference checks leave unmeasured printing and machining requirements open. The reference exporter can produce only a draft.

### 12. Empty gates and missing decisions

The [domain checks](../../../engine/crates/solid-domain/src/lib.rs) require the complete set of eight gate IDs and positive results. Missing or repeated checks fail. [Session restore](../../../engine/crates/solid-cli/src/session/projects.rs) requires the actual approved DFM option. Blank projects and missing DFM records cannot imply approval.

### 13. Decision paths and release checks

[Desktop studies](../../../studio/src/state/process_study.rs) and [engine studies](../../../engine/crates/solid-cli/src/session/comparison.rs) let an operator inspect all five processes. The [downloaded samples](process-samples.zip) are opened in eight separate desktop runs. Check [a 300 mm spacer](processes.html#design/4/0) for two build limits and compare [centimetres](processes.html#design/6/0) with [millimetres](processes.html#design/7/0). The [plate comparison](processes.html) checks quantity, tooling, current assignment and retained pending state. A [broken panel](processes.html#design/5/0) gets a separate stock scenario while part and assembly quotes remain unavailable.

[Process eligibility](../../../studio/src/eligibility.rs) and [process availability](../../../studio/src/state/process_availability.rs) govern proposals, commands, group actions, wall sizing, navigation and confirmation. [Launch overrides](../../../studio/src/launch.rs) invalidate approvals when inputs change. Compare the [oversized part](regressions.html#oversize), [material override](regressions.html#moldcli) and [locked pair](walkthrough.html#run-oversize).

Compare the [fit trials and drift](index.html#release/mechanical/21/G4) and the [structural result](index.html#release/mechanical/21/G5) for the same bracket revision. The CLI no longer signs open decisions during export. A failed reference delivery stays stale. The [release index](../../../engine/crates/solid-domain/src/release_index.rs) checks the inventory, required [process files](../../../engine/crates/solid-domain/src/release_index/outputs.rs) and [engineering evidence](../../../engine/crates/solid-domain/src/release_index/evidence.rs). The [queue reader](../../../engine/crates/solid-deliver/src/release/queue.rs) checks profile, manifest, revision, geometry and related plate files again. [Integration tests](../../../engine/crates/solid-cli/tests/v30_multidomain.rs) alter metadata and recalculate the manifest digest to ensure that a new digest cannot substitute for missing evidence.

### 14. Persistence, contention and recovery

[Storage](../../../engine/crates/solid-domain/src/storage.rs) provides OS locks and unique, exclusive temporary writes. Unix writers lock the project directory and respect an existing marker. An [abandoned marker](regressions.html#stalelock) can be reused after a crash. A stale session cannot overwrite a newer manifest. Saves retain previous snapshot entries, delay the clean transition and roll back failed writes. Chat readers handle the older formats and [reject corrupt history](mcp.html#project_lifecycle_op/4) without replacing it. [Tests](../../../engine/crates/solid-project/src/recovery_tests.rs) force audit failures and verify the original contents. Hard power loss during a multi-file transaction and network filesystem behavior have not been qualified.

### 15. Delivery filenames

[Desktop dispatch](../../../studio/src/delivery.rs) matches the selected FDM member even if the package contains exactly one G-code file. When a pending export finishes, Studio refuses a changed member or printer. The [single-program regression](index.html#tests/15) exercises cancellation, the wrong member and a successful retry. In the [two-member assembly](dispatch-one.html#blocked), selecting the CNC spacer originally queued the only available print. The corrected application refuses the request and accepts [the selected clip](dispatch-one.html#alpha).

Desktop dispatch and the exporter use `solid_domain::delivery_slug`. They share the separator trimming and empty-name fallback. [Printing regressions](../../../studio/src/regression/printing.rs) check identity through preview, issue and queue. The [multi-part queue](dispatch.html#components) preserves both input labels. The [machined spacer](dispatch.html#blocked) cannot claim either print. Selecting [..Clip.Alpha!](dispatch.html#alpha) queues the 40-layer file and [夹片](dispatch.html#unicode) queues the 30-layer file. The audit compares file lengths, hashes, queue order, job IDs and actual bytes in the ZIP. Repeated runs produced identical G-code. Each manifest is checked separately because it also records files with STEP creation times, their dependent hashes and solver timings. The [mixed BOM](walkthrough.html#run-mixed) and [atomic-unit export](mcp.html#deliver_by_atomic_units) also exercise multi-member routing.

### 16. Disconnected engineering engine

[Workspace connection](../../../studio/src/workspace.rs) records a terminal error when no MCP worker is available. [Delivery](../../../studio/src/delivery.rs) and [analysis](../../../studio/src/engineering.rs) can leave the waiting state. Tests cover failed startup and recovery following a new connection.

### 17. IPC and worker lifetime

The [stdio transport](../../../studio/src/mcp_transport.rs) interrupts an obsolete request when the project generation changes. It discards the channel on invalid output or an ID mismatch. The [Octos bridge](../../../studio/src/octos_bridge.rs) retains child ownership through cancellation. [SLA slicing](../../../studio/src/sla_slicer.rs) handles thread startup, failed sends, dropped replies, invalid layer indices and retry. Tests exercise interruption and disconnection. No external chat service was needed for these checks.

### 18. Molding and snap-fit drawing

[Molding](../../../studio/src/viewport3d/molding.rs) supplies geometric normals and resets the extra shader state before drawing sliders and the sprue. [Snap animation](../../../studio/src/snap_view.rs) prepares weighted vertices for the active region, bounds refinement and guards a zero beam length. The [powder view](../../../studio/src/viewport3d/powder.rs) reuses its section geometry. The replay checks visible states and scene changes. It does not certify every possible lighting or clipping combination.

### 19. Invalid inputs and panic paths

The shortened identifiers use UTF-8 boundaries. Non-finite inputs are checked before numeric operations and sorting. [CTB encoding](../../../engine/crates/solid-moldflow/src/ctb.rs) checks mask rectangles before thumbnail access. [Fill playback](../../../studio/src/fill_view.rs) handles missing traces. The [launch audit](index.md#launch-checks) includes malformed quantities and selectors, incomplete geometry and refused operations.

### 20. Module boundaries and duplicate checks

Shared code owns material lookup, mesh identity, component pricing, project storage, [staged publication](../../../engine/crates/solid-deliver/src/publication.rs) and receipt structure. The desktop retains local rendering, geometry previews and independent artifact readback. It still links Rust libraries and calls the worker over stdio. Those interfaces must agree on the selected member, geometry, units, revision and prices.

The [MCP entry point](../../../engine/crates/solid-cli/src/mcp.rs) went from 3,459 lines to 392, the [domain root](../../../engine/crates/solid-domain/src/lib.rs) from 3,472 to 214 and the [desktop regression root](../../../studio/src/regression.rs) from 3,387 to 83. These counts cover the entry files. Follow a change across modules using these examples.

- Project save. The [tool catalog](../../../engine/crates/solid-cli/src/mcp/catalog.rs) defines the public request. The [typed project handlers](../../../engine/crates/solid-cli/src/mcp/projects.rs) and the [CLI project commands](../../../engine/crates/solid-cli/src/bin/solid_gen/projects.rs) use the [engine session](../../../engine/crates/solid-cli/src/session/projects.rs). For changes to [project storage](../../../engine/crates/solid-project/src/lib.rs), check [recovery](../../../engine/crates/solid-project/src/recovery_tests.rs) and [desktop reopen behavior](../../../studio/src/regression/workspace.rs).
- Assembly import. The [loader](../../../engine/crates/solid-ingest/src/assembly.rs) delegates [URDF](../../../engine/crates/solid-ingest/src/assembly/urdf.rs), [coordinate transforms](../../../engine/crates/solid-ingest/src/assembly/transforms.rs) and [geometry](../../../engine/crates/solid-ingest/src/assembly/geometry.rs). Follow the [assembly records](../../../engine/crates/solid-domain/src/assembly.rs) into [session decisions](../../../engine/crates/solid-cli/src/session/assembly.rs) and the [desktop graph](../../../studio/src/model/graph.rs). The obsolete desktop JSON parsers were removed.
- Resin preview. The [slicer](../../../engine/crates/solid-moldflow/src/sla_slicer.rs) uses shared [poses](../../../engine/crates/solid-moldflow/src/sla_slicer/pose.rs), [drainage](../../../engine/crates/solid-moldflow/src/sla_slicer/drainage.rs) and the [SLD1 reader and writer](../../../engine/crates/solid-moldflow/src/sla_slicer/sld1.rs). Compare the [preview controls](../../../studio/src/model/printing.rs), [rendering](../../../studio/src/viewport3d/resin.rs) and [released layer checks](../../../studio/src/issued/resin.rs).
- Filament delivery. The [delivery records](../../../engine/crates/solid-domain/src/delivery.rs) and [release index](../../../engine/crates/solid-domain/src/release_index.rs) identify what was issued. The desktop [reads the files](../../../studio/src/issued/filament.rs) before [requesting a print](../../../studio/src/delivery.rs). The [device handler](../../../engine/crates/solid-cli/src/mcp/devices.rs) and [queue reader](../../../engine/crates/solid-deliver/src/release/queue.rs) verify the request at dispatch.
- Desktop controls. The [layout](../../../studio/src/ui_dsl.rs) registers each panel. The [allocation panel](../../../studio/src/ui_dsl/allocate.rs) generates repeated control IDs and matching action tables together. Follow a [viewport gesture](../../../studio/src/viewport3d/input.rs) into the [scene](../../../studio/src/viewport3d.rs), then use the [widget inspector](layout.html) to locate the recorded control.

### 21. Reproducible JIT runs

[Source preparation](../../../tools/prepare_sources.py) verifies pinned inputs, creates a local mirror and uses the installed runner and helpers. [Compatibility edits](../../../tools/jit-compat.json) apply only in private overlays with checked input and output hashes. The [STEP setup](../../../tools/jit_deps.py) recognizes the pinned macOS converter by digest when supplied by path. Installed libraries take priority. The launcher leaves a different custom executable on its configured runtime. The [launcher](../../../tools/solid-jit.py) accepts both load spellings and project manifest paths, isolates captures and preserves failures even if another target selected zero tests. [Headless capture](../../../tools/headless.rs) observes application exit status. If the Makepad event loop has logged its own shutdown, the driver allows up to 90 additional seconds for the JIT launcher to exit. A timeout, nonzero exit or JIT error still fails the capture. Use [strict mode](README.md#repeat-the-real-application-run) for recorded runs. The separate complete historical SO-102 bundle was unavailable. Its missing-input behavior was exercised.

### 22. Version control, packages and artifacts

A local Git baseline preserves the starting source. The [workspace manifest](../../../Cargo.toml) and [lockfile](../../../Cargo.lock) cover 12 project packages at version 3.0.0. Original license terms are retained. Locked offline Cargo metadata and dependency resolution were checked. Development and integration used Relax JIT only. A native build and native Cargo tests were outside this run.

The [archive inventory](../../../tools/local_artifacts.py) keeps superseded executables, bundles, output, prior evidence and large historical media outside the source tree. It supports verification and restoration without overwriting existing paths. The original projects retain their recorded hashes, including legacy path strings. Exported replay records replace local working directories with labels. [Packaging](../../../tools/prepare_handoff.py) checks the current snapshot independently of old binaries and historical target observations. There was no remote sync.

## Interpretation

The [verification guide](README.md) gives the exact commands and release outcomes. The [ADR comparison](adr.html) separates tested behavior from design differences. Physical process qualification, remote deployment, instrumented validation, clean-machine installation and a production security assessment remain separate work.
