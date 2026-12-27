# Mission E.1 — `sw-engine` v1.2: `.solidproj` Project Lifecycle, Cross-Stage Asset Manifest & Sandboxed Agent File-Ops MCP (ADR-11)

> **Execution Topology**: Runs natively on M3 Max (`mb-m3-pro`, `/Users/yuechen/solidworks/engine/`), leveraging **all 4 Mac Studios (`ms001`–`ms004`)** via `devhub job submit --batch` with strict RAM/CPU/NI=19/0-GPU guardrails.
> **Authoritative Specs (already synced on M3)**:
> - `/Users/yuechen/solidworks/docs/product/PRD_AND_ADR.md` (`R11.1–R11.3`, `ADR-11`)
> - `/Users/yuechen/solidworks/docs/ux/HD_DESIGN_SPEC.md` (Section III & Section V v1.2)
> - `/Users/yuechen/solidworks/docs/ux/ld/LD-11_project_hub_lifecycle.png` & `LD-11B_project_menu_assets.png`

---

## Mandatory Guardrails (5-Machine DevHub Fleet)
- **`ms001`–`ms003`**: `--cores 6 --ram-gb 10`, `CARGO_BUILD_JOBS=6 RAYON_NUM_THREADS=6 RUST_TEST_THREADS=4 CARGO_PROFILE_RELEASE_LTO=false`, `nice -n 19`, `slots.gpu=0`.
- **`ms004` (elastic Qwen4 co-host)**: `--cores 4 --ram-gb 6`, `CARGO_BUILD_JOBS=4 RAYON_NUM_THREADS=4 RUST_TEST_THREADS=2 CARGO_PROFILE_RELEASE_LTO=false`, `nice -n 19`, `slots.gpu=0`.
- Keep all Rust workspace crates 100% pure Rust (zero OCCT/Homebrew link dependency on `ms001`–`ms004`).

---

## Deliverable 1: New Pure-Rust Crate `crates/solid-project/` (`.solidproj/` Bundle Engine)
Implement the full `.solidproj/` project directory bundle format (`schema_version = "1.2"`):
```
<Name>.solidproj/
├── project.json          # Single-source manifest: schema_version, project_id, name, timestamps, active_stage, zoom_level, fullscreen, dirty, delivery_stale, unsaved_summary[], studio_state, manifest_entries[] (path, stage, kind, size_bytes, sha256, status, display_title, display_sub)
├── 01_brief/             # Imported .stp / .urdf / .xls / .pptx assets & brief/zones JSON
├── 02_explore/           # L0–L3 zoom variants & Pareto/proposal snapshots JSON
├── 03_tune/              # DFM decisions, BOM TCO ledger JSON, OCCT edited STEP, Moldflow & OpenFOAM cases
├── 04_ship/              # 8-Gate signoff JSON & 4-process delivery pack / .zip
├── snapshots/            # Named milestone snapshots (<label>_<ts>.json)
├── agent_log/            # Append-only audit.jsonl recording every Project & FS operation with timestamp, op, path, sha256
└── .trash/               # Recoverable soft-deleted files (NEVER irreversible hard delete!)
```

### A. Project Lifecycle Operations (Atomic, Crash-Safe)
1. **`project_new(name, root_dir, template)`**: creates `<root_dir>/<SafeName>.solidproj/` with all subdirectories, initializes `project.json` (`template = "blank"` or `"adora_nano"`), writes atomically (`.tmp` + `rename`), sets active project, logs audit event.
2. **`project_load(project_path, force_discard_dirty)`**:
   - If another project is currently open & `dirty == true` and `!force_discard_dirty`, returns structured `dirty_guard_required` error with `unsaved_summary` (never silently loses user work!).
   - Validates `project.json`, verifies SHA-256 of tracked files (reporting `verified / modified / missing`), restores full `StudioState` (stage, zoom level, fullscreen, batch volume, BOM, DFM, Moldflow G1, 8-Gates), sets active project.
3. **`project_save(snapshot_label: Option<String>)`**:
   - Atomically writes updated `project.json` + stage state JSON files (`01_brief/brief_state.json`, `02_explore/zoom_l0_l3_variants.json`, `03_tune/bom_tco_ledger.json`, `04_ship/signoff_8gates.json`), recalculates SHA-256 checksums, clears `dirty = false` & `unsaved_summary`, optionally writes a named snapshot in `snapshots/`, logs audit event.
4. **`project_save_as(dest_path, new_name)`**:
   - Recursively clones the entire active `.solidproj/` bundle (all 4 stage directories, assets, snapshots, state — excluding `.trash/`) to `<dest_path>` as an independent new project with a fresh `project_id` and updated `name`, atomically writes new `project.json`, switches active project to the new branch, clears `dirty`, logs audit event.
5. **`project_close(save_before_close, force_discard)`**:
   - If `dirty == true` and `!save_before_close && !force_discard`, refuses with structured `dirty_guard_required` + `unsaved_summary`.
   - If `save_before_close`, performs atomic `project_save` first.
   - Cleanly clears active project context (returning `closed_project_path` + `status = "closed"`), logs audit event.
6. **`project_status()`**: returns active project metadata, `dirty`, `delivery_stale`, `unsaved_summary`, exact per-stage file counts (`brief`, `explore`, `tune`, `ship`, `total`), recent snapshots, and integrity status.

### B. Complete Sandboxed Agent File-Ops API (Security-First!)
Every `fs_*` operation MUST enforce strict project-root sandboxing:
- Reject any call when no project is currently open (`no_active_project`).
- Canonicalize & reject `..` traversal, absolute paths (except `source_abs_path` in `fs_import_asset`), null bytes, and symlink escapes outside `<ActiveProject>.solidproj/`.
- Record every mutating call in `agent_log/audit.jsonl`.
1. **`fs_list(stage, rel_dir)`**: lists files inside project (filterable by `all | brief | explore | tune | ship | snapshots | trash`), returning relative path, stage, size, SHA-256, modified status, and consumer display metadata.
2. **`fs_read(rel_path, max_bytes)`**: safely reads UTF-8 text/JSON/URDF/Markdown/CSV (bounded by `max_bytes`, default 256 KB); for binary CAD/office files (`.stp`, `.stl`, `.3mf`, `.xlsx`, `.pptx`, `.zip`, `.png`), returns structured metadata (size, SHA-256, format magic, header preview) instead of failing on UTF-8!
3. **`fs_write(rel_path, content, stage)`**: atomic `.tmp -> rename` write inside project sandbox, updates `project.json` manifest entry + SHA-256, marks `dirty = true`, sets `delivery_stale = true` if stage is `01_brief`/`02_explore`/`03_tune`, logs audit event.
4. **`fs_import_asset(source_abs_path, stage, copy_mode)`**: copies (default) or links an external file (`.stp`, `.stl`, `.urdf`, `.xls`, `.pptx`, `.md`, etc.) into the corresponding stage folder (`01_brief/`..`04_ship/`), computes SHA-256, registers in `project.json`, marks `dirty = true`, logs audit event.
5. **`fs_move_or_copy(src_rel_path, dst_rel_path, mode)`**: moves (`mode="move"`) or copies (`mode="copy"`) within the project sandbox and atomically updates `project.json` manifest references & stage assignment.
6. **`fs_delete(rel_path, restore_from_trash)`**:
   - Default (`restore_from_trash = false`): moves the file into `.trash/<ts>__<encoded_rel_path>` (NEVER hard deletes!), removes active manifest entry, marks `dirty = true`, returns `trash_id` for instant recovery.
   - When `restore_from_trash = true`: restores a file from `.trash/` back to its original (or specified) relative path and re-registers it in `project.json`!

---

## Deliverable 2: CLI (`solid-gen`), 24-Tool `solid-mcp` & Real Seeded `.solidproj/` Workspace
1. Wire `solid-project` into `solid-cli`:
   - CLI subcommands: `solid-gen project {new|load|save|save-as|close|status|list}` and `solid-gen fs {list|read|write|import|move|copy|delete|restore}`.
   - **`solid-mcp`** (upgraded from 12 → **24 tools** total): expose all 12 v1.0/v1.1 tools + `project_new`, `project_load`, `project_save`, `project_save_as`, `project_close`, `project_status`, `fs_list`, `fs_read`, `fs_write`, `fs_import_asset`, `fs_move_or_copy`, `fs_delete`.
   - Maintain stateful active project inside the `solid-mcp` session so existing tools (`dfm_apply_decision`, `bom_switch_process`, `zoom_navigate`, `moldflow_run_fast`, `deliver_export_pack`) automatically mark the active project `dirty` / update `delivery_stale` and write artifacts into the active project's stage folders when a project is open!
2. Seed **3 real verified `.solidproj/` projects** under `/Users/yuechen/solidworks/projects/`:
   - `AdoraNano_SO102.solidproj` (matching `LD-11` & `LD-11B`: real linked stage files totaling exact **61** tracked entries: `4` Brief + `4` Explore + `49` Tune [OCCT STEP + Moldflow + 48 OpenFOAM files? Ensure exact `4+4+49+4 = 61` manifest reconciliation!] + `4` Ship, 200-unit TCO `¥1,666` with G1 adopted, `8/8 Gates PASS`)
   - `AdoraNano_5k_Steel.solidproj` (created via REAL `project_save_as` from `AdoraNano_SO102.solidproj`, switched to `5,000` units `¥576 / 台` & `718H` steel mold!)
   - `SO-102_Shoulder_Proto.solidproj` (20-unit L2 shoulder prototype `¥148 / side`, `19` linked files, `Tune` active)
3. Update `/Users/yuechen/.octos/skills/solid-gen/SKILL.md` documenting all **24 MCP tools**, `.solidproj/` workflow, and security rules.

---

## Deliverable 3: Comprehensive Tests, 5-Machine DevHub Batch & Report
1. Write thorough unit + integration + **security negative tests** in `solid-project` & `solid-cli`:
   - Full lifecycle round-trip: `project_new` → `fs_import_asset` → `fs_write` (verifies `dirty=true` & `delivery_stale=true`) → `project_close` rejected with `dirty_guard_required` → `project_save(snapshot="v1.2")` → `project_save_as` independent fork → `fs_move_or_copy` → `fs_delete` to `.trash/` → restore from `.trash/` → `project_close` → `project_load` verifying full state & SHA-256!
   - **Sandbox security tests**: explicitly test and assert rejection of `../etc/passwd`, `/etc/hosts`, symlink pointing outside `.solidproj/`, and `fs_write` with no open project.
   - Live release `solid-mcp` stdio JSON-RPC 2.0 round-trip asserting `tools/list` returns **24 tools** and exercising `project_*` + `fs_*` live!
2. Run a real **5-machine Makepad DevHub parallel verification batch (`devhub job submit --batch`)** across **`ms001`–`ms004` + M3** with exact RAM/core/NI=19/LTO=false/0-GPU guardrails (`cargo test`, `cargo clippy --workspace --all-targets -- -D warnings`, `solid-project` security suite).
3. Write your final verified report to **`/Users/yuechen/solidworks/out/ENGINE_V1_2_REPORT.md`**.
