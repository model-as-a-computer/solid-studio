# Solid Studio

A Makepad desktop for importing assemblies, comparing manufacturing processes, adapting individual parts and checking a delivery package. The desktop speaks JSON-RPC over stdio to its local engineering engine.

[Guided tour](docs/verification/studio-v3/index.html) · [Engineering evidence](docs/verification/studio-v3/engineering.html) · [Test index](docs/verification/studio-v3/index.html#tests) · [Desktop walkthrough](docs/verification/studio-v3/walkthrough.html) · [11 repair replays](docs/verification/studio-v3/regressions.html) · [Multi-part print queue](docs/verification/studio-v3/dispatch.html#cnc) · [65 MCP tools](docs/verification/studio-v3/mcp.html) · [Review findings](docs/verification/studio-v3/REPAIRS.md) · [Inspect controls](docs/verification/studio-v3/layout.html) · [本机验收](docs/verification/studio-v3/handoff.html) · [逐条核对 ADR](docs/verification/studio-v3/adr.html)

**Use the JIT launcher for the current code.** The local review leaves the three reference assemblies in draft. All printer operations use virtual devices. The offline pages above are available in the verified evidence folder. A source-only Git checkout omits generated reports and media.

## Run the updated source

On a new checkout, prepare the pinned sources from the installed Makepad and Fab trees. The setup tool verifies their identities, builds an offline source mirror and checks Cargo metadata. It keeps generated dependencies in the user cache. No native compilation is involved.

~~~sh
python3 -B tools/prepare_sources.py --offline
cargo metadata --locked --offline --format-version 1 > /dev/null
~~~

Then start the app and its matching engine with the installed Relax JIT runner.

```sh
python3 tools/solid-jit.py --offline
```

This opens a persistent workspace in `~/.local/share/solid-studio-jit/workspace`. The earlier Studio, MCP and generator executables are archived outside the working tree. The installed OCCT helper is reused. Use `--workspace /absolute/path` to choose a different persistent workspace. Opening a project in a normal interactive session can write preferences and edits.

Studio accepts a literal `$SOLIDWORKS_HOME/` prefix in file path fields for documents under the workspace. It expands this specific prefix without running a shell. Isolated runs show workspace-relative paths so captured dialogs and messages keep the useful part of the filename. Copying a path to the clipboard still provides the absolute filename.

The project Hub shows the current directory above its search box. It lists six projects per page. Search by display name or folder name, use **清除** to show the full list and **刷新** to rescan after a move. Projects under another root stay in place. Use **选择工程** to open their `.solidproj` folder or pass the workspace that contains `projects/`. In an interactive window, `~/` in the path field resolves to the launching user’s home. A new JIT window uses a fresh code snapshot. Save changes in an earlier window before editing the same project elsewhere.

For a model, put Studio arguments after `--`. To try the app without a model, use the sample in the project hub.

```sh
python3 tools/solid-jit.py --offline -- --load /path/to/part.stl --stl-unit mm --stage allocate --batch 200
python3 tools/solid-jit.py --offline -- --load /path/to/design.solidproj
python3 tools/solid-jit.py --offline --cli -- assembly --help
python3 tools/solid-jit.py --offline --mcp --workspace /absolute/path/to/private-workspace
```

A local MCP client uses the [stdio interface](docs/mcp/solid-gen-SKILL.md). Supply a dedicated workspace that contains only files the client can use. The CLI accepts paths relative to the directory where it was started.

- Import URDF with its dependencies, STL (one file or a folder), STEP or 3MF. Confirm the physical scale for STL. The command line also accepts `cm`, `inch` and `m`.
- A project records the source digest, archived inputs, manufacturing decisions and revisions. If the original changed, verify the suggested copy or relink a matching model. For legacy projects, read the migration summary and resolve conflicting values before saving a new branch. Retain the original for its historical approvals.
- The Ship screen distinguishes review packages from locally validated revisions. Check the individual gate results, machine, material, dimensions and artifact inventory. A draft, unverified machine format or preview has no manufacturing approval. Print tests use a virtual queue. A local pass does not certify a physical machine or a part.

### Read a disabled process

In **3 Adapt → 工艺仿真**, all five process tabs stay in place. A gray tab does not accept clicks. Read the line below the tabs for the reason. Changing the part, the confirmed process pool or the group lock recalculates availability. A locked group needs a common route and, for SLA, at least one common tray orientation.

A source mesh marked **原模型** is available for section inspection. It has no toolpath or layer playback. On a valid part, try a different enabled orientation if the selected SLA pose exceeds the envelope. A real stack with unvented sections or a powder tray with trapped material remains available for inspection, with confirmation disabled. Opening a tab alone never approves a part.

### Launch a specific operation

Studio validates launch options and resolves the component before applying edits. A missing or ambiguous component cancels the command. Use a full ID when names are similar. The aliases `tiny`, `smallest` and `washer` target the smallest hardware item, falling back to the smallest member. A startup note marks the largest face of the selected member. Check the marked face before applying an allowance.

```sh
python3 tools/solid-jit.py --offline -- --load /path/to/assembly.stl --stl-unit mm \
  --stage adapt --process cnc --submode 3axis --part m03_part_02 --scope part
python3 tools/solid-jit.py --offline -- --load /path/to/assembly.stl --stl-unit mm \
  --stage import --view peel --peel 75 --color stress --load-kg 1.5
```

Replace the example paths and member ID with your own. See the [launch checks](docs/verification/studio-v3/index.md#launch-checks) for exact arguments and screenshots.

| Option | Values |
|---|---|
| `--batch`, `--load-kg` | 1 to 50,000 whole units, 0.01 to 20 kg |
| `--stage` | `hub`, `import`, `allocate`, `adapt`, `ship` |
| `--process` in Adapt | `fdm`, `cnc`, `sls`, `sla`, `mold` |
| `--submode` | CNC `3axis` or `5axis`, SLA `msla`, `laser` or `hollow`, molding `morph`, `demold`, `moldflow` or `cooling` |
| `--subtab`, `--scope` | `process`, `wall`, `datum`, `fit` and `part` or `unit` |
| `--view`, `--color` | `full`, `peel`, `section`, `interior` and `process`, `progress`, `material`, `cost`, `stress` |
| `--shipview` | `dual`, `guide` or `bom` |

Use `--stage adapt --process fdm` to preview filament output. Confirm the selection in Adapt to change the manufacturing route. Launching Ship directly uses the current process assignments. Review the assigned route before exporting.

FDM shows elapsed seconds while a preview runs. Use **停止切片** to stop it, then **开始切片** to try again. Changing the selected part or slicing parameters cancels superseded work. Studio reuses small, verified preset previews when the geometry, orientation, printer, filament and settings match. The playback percentage measures moves in the selected layer. The layer rail uses actual extrusion Z coordinates, including intermediate support levels. The remaining model shares the exact bed placement and rotation of the toolpath.

The planner normally uses up to four threads, subject to available cores and `MAKEPAD_CPU_CORES`. Set `RAYON_NUM_THREADS=1` for a serial comparison. The [desktop timing test](docs/verification/studio-v3/fdm_timing.py) checks the preview bytes in both modes.

If the part fails the solid check, **检查截面** opens a temporary section of the original mesh. Use **返回 FDM** or Esc to restore the previous camera. Repair the source geometry and reimport it to slice that part. When available, **切换并试切** selects the named closed part for a separate preview. This leaves the original mesh and process assignment intact.

A launch can request `--optimize`, `--fix-fit`, `--commit-all`, `--export-units` and `--dispatch-print`. Confirming process choices does not approve manufacturing. Each export needs its own checks. Select the FDM member to queue, even if the package contains only one G-code file. Changing the member or printer during a pending export cancels the queued request. Dispatch remains local and virtual.

### What the molding results establish

Studio uses a surface fill estimate and a separate finite-volume cooling model for the active part. The M02 OpenFOAM reference run uses fixed polymer viscosity and density. Its Cross-WLF and Tait function object writes diagnostic fields at output times. Those fields never feed back into momentum, energy or phase transport. A case template only passes file structure checks. A recorded study replays existing fields.

The thermal distortion estimate uses C3D8I bricks with incompatible displacement modes. Cells inherit the volume fractions and averaged loads of the nested cooling grid. CalculiX compares node displacements for the same grid, constraints, stiffness weights and equivalent loads. Agreement measures numerical consistency. Predictive accuracy still needs mesh convergence studies, grade-specific data and measurements on molded parts.

### Compare an archived molding study

Open `reconciliation_3d.json` with the accompanying mesh and field files in place. The MCP tool `moldflow_verify_3d_batch` accepts `recording_path`, an optional `tool_step` and `factory_pptx`, and unique `gate_candidates` selected from `G0` to `G3`. With no recording it exports reference input templates. See the [recording comparison](docs/verification/studio-v3/walkthrough.html#run-study) for observed discrepancies. A comparison cannot establish a fresh OpenFOAM result. For a separate native solver installation, the launcher recognizes `SOLID_FOAM_APP`, `SOLID_FOAM_CLI` and `SOLID_OPENFOAM_PLUGIN`.

## Verify in isolation

```sh
python3 -B tools/solid-jit.py --offline --strict --check
python3 tools/solid-jit.py --offline --test all
python3 tools/solid-jit.py --offline --walkthrough "$(mktemp -d)" --filter electronics
```

For full coverage, supply the directory containing `adora_nano.urdf` and its matching mesh tree. The runner copies the fixture. Without it, the walkthrough skips the corresponding robot and legacy migration scenarios.

```sh
python3 tools/solid-jit.py --offline --strict --test all --robot "$ROBOT_DIR"
report=$(mktemp -d)
python3 tools/solid-jit.py --offline --strict --walkthrough "$report" --robot "$ROBOT_DIR"
open "$report"
```

Strict verification requires the robot fixtures, CalculiX, the STEP converter and OCCT DRAW. A full walkthrough also requires sips and PyMuPDF. Engine tests copy the factory presentation and motor-plate STEP from the AdoraNano_SO102 example. Use `--reference-brief` to select another copy. A complete legacy SO-102 inventory check also takes `--so102` and the full Adora STEP and XLS set. Without that inventory the test checks that the importer rejects an incomplete bundle. The test transcript identifies which inputs ran.

The walkthrough drives the real desktop with Makepad Remote. It records screenshots, visible controls, emitted events, scenario results, file checks and coverage. A failed assertion exits nonzero. `--check`, `--test`, `--capture` and `--walkthrough` always use private workspaces. Add `--keep` to retain the session directory, including the private projects and logs.

A smaller custom run can use an action file. Use one command per line, wait for the engine or a specific operation, click a visible widget with `!id` and request a screenshot with `@name`. See [the recorded actions](tools/walk/) for pointer, keyboard, drag, resize and file operations.

```sh
capture=$(mktemp -d)
printf '%s\n' 'until engine' '!btn_ai_toggle' '~500' '@chat' > "$capture/actions.txt"
python3 tools/solid-jit.py --offline --capture "$capture" --actions "$capture/actions.txt" -- \
  --load /path/to/part.stl --stl-unit mm --stage import
```

## Local dependencies

- The launcher uses Python 3, Relax and its matching standard library. Set `RELAX` and `RELAX_STD` to override discovery. It stages a private Makepad workspace and a private registry for each run. It never launches a native build.
- The root `Cargo.toml` and `Cargo.lock` cover the 12 project packages. All inherit version 3.0.0 and a common JSON round-trip policy. The engine retains its Apache-2.0 license. Studio and the shared packages retain their original dual-license terms. The active engine dependency tree uses glam 0.33.2. Cargo also records optional nalgebra conversions for three earlier versions.
- The tested Apple Silicon setup uses [pinned sources](tools/source-lock.json) for Makepad `0a20972` and Fab `ea7b8d1`. The source preparation tool creates a local ignored `makepad` link and Cargo mirror configuration. Its registry uses checksum-verified archives. The JIT runner verifies both sides of its [private compatibility edits](tools/jit-compat.json). Set `MAKEPAD_ROOT` to the Makepad tree containing `libs/csg/csg_cad` and `FAB_ROOT` to the tree containing `apps/apps/fab/slicer` if discovery fails.
- A runner from a Relax checkout can also use its sibling `libs/relax/compiler/std`. Studio, the shared crates and the engine share one logical Makepad root. The launcher maps it into a private directory. [Layout and transfer notes](docs/verification/studio-v3/HANDOFF.zh-CN.md) explain the separate DevHub preview.
- The existing `bin/solid-occt-cli` needs compatible OCCT libraries. In a fresh checkout set `SOLID_OCCT_CLI` to its absolute path. The launcher can pair the verified Apple Silicon converter with the same cached library set from either location. For another build supply compatible installed libraries. If this file is absent, the launcher can reuse a matching, checksum-verified copy in `out/bin/`. Use `--occt-libs` for an installed library directory and `SOLID_DRAW_EXE` for an existing DRAWEXE installation. Startup probes the converter. A separate shape and projection check is required for verified CAD outputs. `--no-step` is for workflows that do not use STEP.
- Offline mode uses the installed source registry and verified cache at `~/.cache/solid-studio-jit/archives`. On a new machine, omit `--offline` once to allow retrieval of missing locked crates and the pinned macOS ARM64 runtime archives. See [dependency preparation](tools/jit_deps.py).
- CalculiX is detected via `SOLID_CCX` or `ccx` on the path. `--no-ccx` disables that cross-check. The default timeout is 120 seconds per solve. `SOLID_CCX_TIMEOUT_SECS` accepts an integer from 1 through 3600. Recorded OpenFOAM studies, current surface previews and freshly solved volume fields have different provenance.

## Local evidence and archives

Git tracks source, test fixtures and the review scripts. Keep user projects, generated evidence and release candidates out of Git. Use `python3 -B tools/local_artifacts.py --verify` to check the original release archive on this workstation. The inventory covers the old executables, superseded bundles, previous output and historical media. The [archive tool](tools/local_artifacts.py) supports a separate restore operation into vacant locations. It refuses to overwrite current work.

The [reproduction guide](docs/verification/studio-v3/README.md#repeat-the-real-application-run) describes how to refresh the evidence. The offline ZIP contains recorded results and their verified source files. It omits customer project folders, the JIT runner, the local dependency cache and release executables.

## Review and implementation

Start with the [verification report](docs/verification/studio-v3/README.md), [original headless review](docs/review/studio-v3/README.md) and [product decisions](docs/product/PRD_AND_ADR.md). The implementation lives in [Studio](studio/src/), the [engine crates](engine/crates/), [geometry](shared/solid-geometry/) and [Fab adapter](shared/solid-fab/).
