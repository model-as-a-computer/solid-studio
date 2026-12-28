---
name: solid-gen
description: Use the local Solid Studio 3.0 CLI and stdio MCP server for CAD intake, manufacturing estimates, project revisions, package checks and virtual printer review.
license: Apache-2.0
---

# Solid Studio engine

Run from the checkout with the [JIT prerequisites](../../README.md#local-dependencies). The server advertises 65 tools. The [offline walkthrough](../verification/studio-v3/mcp.html) shows a real call to each, with its schema, inputs, output and selected checks. The [session record](../verification/studio-v3/mcp.json) includes 139 calls with 24 expected refusals. Recorded paths use `$WORKSPACE`, `$SESSION` and `$SOURCE` for the private data, JIT and source directories.

## Start a session

Create a workspace for one trusted local client. It will contain projects, references and exports. Put the intended inputs inside it. The sample command copies only the two-body fixture.

~~~sh
work=$(mktemp -d)
mkdir -p "$work/refs"
cp tools/fixtures/regressions/complete.stl "$work/refs/"
python3 -B tools/solid-jit.py --offline --mcp --workspace "$work"
~~~

The launcher reads one JSON-RPC 2.0 object per line from stdin. Send `initialize`, `notifications/initialized`, then `tools/list`. Each request must have its own ID. Replies use `result.isError` for tool failures. A successful RPC can still report a blocked part, a provisional calculation or a draft. Check the fields in `result.structuredContent`.

~~~json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"local-review","version":"1"}}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}
~~~

For a one-shot command, start a separate CLI invocation. The CLI resolves relative paths from the launch directory. It accepts local operator paths directly. Keep untrusted arguments out of the shell.

~~~sh
work=$(mktemp -d)
python3 -B tools/solid-jit.py --offline --cli -- assembly load \
  --path tools/fixtures/regressions/complete.stl --batch 50 --out "$work/model" --json
python3 -B tools/solid-jit.py --offline --cli -- assembly compare \
  --path tools/fixtures/regressions/complete.stl --part-id Arm --stl-unit mm --batch 200 --json
python3 -B tools/solid-jit.py --offline --cli -- assembly --help
~~~

## Choose a design

`project_new` and CLI `state` default to a blank project. Use `state --project /path/to/design.solidproj` for a stored project or `state --template adora_nano` for the named example. The two reference templates `adora_nano` and `so102_shoulder_proto` share the historical robot study. Only those workflows use the four plan comparison, the shoulder ledger or M02 runner costs. The standalone `ingest`, `explore`, `zoom`, `moldflow`, `dfm`, `bom` and `deliver` commands are reference workflows.

Use `cad_load_assembly` for an actual design. On a design switch, read the new part IDs and discard any previous selection. Use the current model for `zones_update` and `printer_slice_plate`. A plate preview carries no release approval. For `solid-gen print slice`, specify `--path` and, where needed, `--part`. The reference plate requires `--template adora_nano`.

## Compare a member before committing

Call `node_explore_options` with a valid `part_id` and optional `batch_qty`. In the CLI, use `assembly compare`. It requires `--part-id` when the model has several parts. A quantity used in this trial does not alter the project's batch. The [interactive comparison](../verification/studio-v3/processes.html) links each example to its retained request.

- `study.processes` lists `fdm`, `mold`, `cnc`, `sla` and `sls_mjf`. Check `geometry_block` and `next_check`. A clear geometry screen leaves process, group, material, user approval and release checks outstanding.
- `unit_cost_cny` and `batch_cost_cny` already include `tooling_included_cny`. Use `difference_per_piece_cny` for the change relative to the assignment. Inspect `shared_tooling` and `assignment_members` for a locked group. A selected member's cost is only its contribution.
- `budget_basis` is `member` for a valid solid, `solid_stock` for an independent solid block estimate or `unavailable` when thickness or dimensions are missing. Do not add proxy prices to a BOM or interpret a subtotal as a finished price. If `rollup.unpriced_part_ids` is nonempty, the project price is pending.
- In an imported assembly, `moldflow_drag_gate` identifies the member geometry. A component named `m02` does not select a stored reference or qualify an estimate as a verified volume solve.

Compare the reply with **工艺报价** in the desktop toolbar at the same quantity and material settings. The [desktop quotation](../verification/studio-v3/processes.html#quote/200) shows one row per process. `batch_cost_cny` already includes `tooling_included_cny`. Only compare a unit price to the existing assignment when `difference_per_piece_cny` is present. Preserve a missing value in exports. Keep estimates separate from production approvals.

## From assembly to review

1. Use `brief_ingest` with `reference_paths` to inspect documents. Use `cad_load_assembly` for the working model. Send an **absolute** workspace path and an explicit STL scale in `stl_unit_mm`. Check the returned body count, IDs, topology and dimensions. Missing URDF dependencies and ambiguous selections require correction.
2. Use `node_explore_options` to inspect geometry and estimates. Treat a hardware hint as provisional. Keep the specification, price and quantity for purchased members. Compare candidates with `mdo_recommend_process_mix` or `octos_optimize_design` and respect group locks and unavailable processes.
3. Use the returned component IDs for editing, slicing and analysis. STEP edits on multi-solid inputs require the occurrence ID from `cad_import_step`. Supply the expected input digest. Verify the readback and confirm the intended member before committing any change.
4. Use `project_save` for a new checkpoint. `project_save_as` requires a separate, vacant destination and invalidates previous approvals. Review the new identity. A legacy template may include a newly generated empty gate record. A conflicted write requires a reload and reconciliation.
5. Use `export_process_deliverables` and inspect `manifest.json`. The receipt must identify the reviewed revision and all eight passing checks. Inspect individual measurements, part geometry and file digests. The reference export and manufacturing-unit previews remain drafts. A successful exporter exit alone grants no approval.
6. For `printer_dispatch_job` send `file_path`, `manifest_path`, `manifest_sha256` and `revision` with the matching profile. The virtual plate start also requires a compatible tray, the approved `.gcode.3mf` file and explicit confirmation. Read `printer_control_status` for actual simulated progress. A `lan_endpoint` request remains local and performs no connection or probe.

The [assembly import](../verification/studio-v3/mcp.html#cad_load_assembly), [two-member commit](../verification/studio-v3/mcp.html#node_commit_decision), [draft export](../verification/studio-v3/mcp.html#export_process_deliverables) and [verified virtual queue](../verification/studio-v3/mcp.html#printer_dispatch_job) show the fields in context. Only the separately approved bore went into that queue. The two-member fixture stayed in review.

## Tool catalog

Use the live schema for required arguments, aliases, units and accepted enum values. The [dispatcher](../../engine/crates/solid-cli/src/mcp.rs) reads the domain catalogs below.

| Area | What to inspect |
|---|---|
| [Design](../../engine/crates/solid-cli/src/mcp/catalog/design.json) | Reference intake, spatial constraints, the Adora example, OCCT edits and recorded molding studies |
| [Projects](../../engine/crates/solid-cli/src/mcp/catalog/projects.json) | Open, save, branch, snapshots, status, guarded files, imports and recovery |
| [Devices](../../engine/crates/solid-cli/src/mcp/catalog/devices.json) | Viewport, gate edits, M02 reference analysis, virtual plate review and playback |
| [Assembly](../../engine/crates/solid-cli/src/mcp/catalog/assembly.json) | CAD loading, peeling, grouping, colors, part suggestions, decisions and bead previews |
| [Manufacturing](../../engine/crates/solid-cli/src/mcp/catalog/manufacturing.json) | Demolding, mold edits, CNC access, SLA poses, pricing, material records, cooling, warpage and ejector checks |
| [Analysis](../../engine/crates/solid-cli/src/mcp/catalog/analysis.json) | STEP import and editing, static load cases and material comparisons |
| [Production](../../engine/crates/solid-cli/src/mcp/catalog/production.json) | Package inventory, virtual dispatch, optimization, project chat and SLA slices |
| [Fit](../../engine/crates/solid-cli/src/mcp/catalog/fit.json) | Process ranking, wall sizing, datums, deformation, sampled yield, contact and drawings |

## Operating limits

- The [path policy](../../engine/crates/solid-cli/src/mcp/access.rs) checks host paths before dispatch. `fs_*` member paths are relative to an open project. `fs_import_asset` reads a permitted source. Use regular files and keep internal state under project manager control. Text reads accept a `max_bytes` value between 64 and 8,388,608. A dirty project needs a save or explicit discard before replacement.
- The server shares the operator's OS identity. Only give it a dedicated, trusted workspace. Keep it on local stdio. A hash identifies bytes and cannot authenticate a human approver. The review did not qualify concurrent hostile filesystem changes, remote clients or multi-tenant deployment.
- CAD and manufacturing calculations screen alternatives. The M02 VOF reference uses constant properties. Cross-WLF and Tait fields are diagnostic outputs. Cooling and C3D8I displacement comparisons test model consistency. Neither is physical calibration. The Adora reference checks cannot approve a new assembly.
- CNC delivers setup information and drawings without machine NC code. SLD and CTB output is for inspection. The virtual queue does not certify a slicer, printer, process or part. See the [repair findings and limits](../verification/studio-v3/REPAIRS.md).
