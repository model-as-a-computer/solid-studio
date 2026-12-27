# Evidence, release claims and replay

[Review](README.md) · [Walkthrough](walkthrough.html) · [Command-line cases](07-startup.md) · [Verifier](verify.py)

## Test boundaries

I drove the existing Apple Silicon **`bin/solid-studio`** executable from the [Relax JIT driver](harness/main.rs), using Makepad Remote events and GPU screen grabs. This checkout lacks the relative Fab and Makepad paths in [studio/Cargo.toml](../../../studio/Cargo.toml). The app under test was the supplied release executable. JIT ran the controller. I used no Cargo build, native compilation or replacement application. This makes the results specific to the supplied product. The cited source explains behavior consistent with the binary. A rebuild from this source was outside the test.

- The four [executable hashes](artifacts.json) include Studio `5f906679a7ff…` and MCP `469ab2b4bf98…`, matching the [Studio report](../../../out/V3_0_STUDIO_REPORT.md#L6) and [engine report](../../../out/V3_0_ENGINE_REPORT.md#L11). The app reported a **hardware Metal** backend, Apple M5 Max, software rendering false. The default surface was 1440 × 900, scale 1.
- I used `MAKEPAD_HIDE_WINDOWS=1`, `MAKEPAD_NO_FOCUS=1`, a private registry and home, and `--remote`. Makepad still reported a logically visible render surface and `key=false`. I targeted the PID of each child I launched. There was no user-window clicking. The [driver](harness/drive.py) resolved live controls to centers, sent pointer, drag, wheel, key, drop, text and resize events, and saved PNGs and UI trees. A settled frame alone does not mean background export is complete.
- No user project was opened in place. The test data, helper copies, output folders, queue, home, cache and logs were private. I verified the SHA-256 of the original **193 project files** and **23 starting source, binary and spec files**. The original app and pre-existing JIT processes were left alone. The evidence omits actual machine jobs. The three attached PDF samples are unmodified inspection artifacts and are unsuitable for production.
- I tested typing and opening paths and the unavailable-picker behavior. I did not operate live macOS file dialogs. I exercised the built-in prompts, local command handling and MCP, with no external Octos account or remote language model. Print dispatch used the virtual queue exclusively. There was no physical device, factory, LAN endpoint or independent mechanical measurement. I did not provision a native OpenFOAM solver or run a separate CalculiX benchmark. These limits matter when interpreting a missing feature.

## Coverage ledger

| Series | Scenario | Launches | PNGs | Center-click requests |
|---|---|---:|---:|---:|
| A | Projects with matching robot meshes, Octos, all five stations, engineering, drafts and release | 6 | 402 | 542 |
| B | Empty library, independent models, STEP dependency retest, printer and window sizes | 2 | 197 | 237 |
| C | Original portable workspace with and then without the fallback drone | 2 | 10 | 8 |
| D | Default and all 23 named Studio bootstrap options across 15 combinations | 16 | 16 | 0 |
| E | Four repeated launches with UI actions after the tool handshake | 4 | 8 | 6 |
| F | Five size thresholds, two same-name launches, one Hub control | 8 | 10 | 5 |
| G | Fresh cache and explicit FDM commitment | 2 | 7 | 9 |
| **Walkthrough** | **All original screenshots in the viewer** | **40** | **650** | **807** |

The **609** main frames A–C include 589 at 1440 × 900, eight at 1024 × 680, five each at 1280 × 800 and 1920 × 1080, and one each at 1180 × 730 and 1168 × 730. The other 41 captures are at the default size. There are no invented frames for the query-only ID 010, failed render 502, or unused IDs 504 and 517. The original numbers were retained for correlation.

The main journey includes **661 saved semantic trees**. I found 256 distinct control path suffixes with advertised actions, on-screen state and positive bounds. All received a click at least once. Two of the 787 main requests reported an event-loop error while resizing. Both navigation controls worked elsewhere. A reused row ID, changing label, hidden modal, subcontrol or every possible combination of inputs is not a distinct test. Keyboard and coordinate-level interactions are additional. The original action labels are terse operator notes. Use the actual frame, app text and preceding commands to resolve an ambiguous label.

**Independent replay check.** I also ran the included stock, mechanical and electronics recipes on three more fresh copies. [The three repeat results](replays.json) summarize another 69 captures, excluded from the figure of 650. Stock reproduced the 28-file steel directory with a drone manifest. Mechanical had 25 files with version 3.0 finishing last twice. Electronics had 26 with version 2.4 finishing last twice. The last two electronics writes were approximately 2.73 seconds apart. All three replay app processes exited successfully. A repeat validates reproducibility of these outcomes on this host. It does not establish how frequently a race will occur elsewhere.

## Evidence map

| Record | How to read it |
|---|---|
| [sessions.json](sessions.json) | All 40 app launches with controller and process-exit evidence, one GPU query, the initial logical window, matching robot input hashes and visible terminology samples. |
| [actions.json](actions.json) | A–C actions, real click coordinates, control census, diagnostic strings, eleven lint results and selected UI text beside each frame hash. Inferred rows identify the initial manual connection and out-of-band resize. |
| [engine-events.json](engine-events.json) | A1–A307 and B1–B142 refer to replies grouped by recording file. Includes request arguments, selected result fields, errors, tool schemas, one unanswered call and five separate engine-only controls. Frame numbers and event numbers are different. |
| [artifacts.json](artifacts.json) | Package folders keyed by nearby frames, 21 inventories, item sizes and hashes, manifest and BOM extracts, two write histories, queues, geometry checkpoints, STEP inspector outputs, source/fixture hashes and library versions. Early snapshots 343 and 352 omit some large-file hashes. |
| [materials.json](materials.json) | All 50 positions of the material picker with the displayed values. Some long labels are truncated by Studio. |
| [startup.json](startup.json) and [dimensions.json](dimensions.json) | Extra D–G launches, observed tool traffic, actual UI strings, input/output hashes and measurements. See [measurement script](harness/measure.py). |
| [Robot guide](documents/353-robot-assembly.pdf), [mechanical guide](documents/444-mechanical-assembly.pdf), [CNC drawing](documents/control-cnc-drawing.pdf) | The first two came from the Studio release directories. The third came from the separate explicit-override control. All are evidence only. |

A and B used a [recording relay](harness/recorder.py) in the isolated `bin` after A091 and throughout B. C used the supplied helper directly. D–G used the relay. It forwards the line protocol to the original executable, records timings and replies and supplies no responses of its own. The relay can affect timing. The robot advisor crash also reproduced directly without Studio. A and B produced 449 replies including eight initializations, seven tool lists and **434 tool responses across 18 distinct tools**. **175 responses** carried an error. This is a count of calls, not independent defects. Repeated materials, negative tests and missing inputs contribute heavily. The robot advisor request that ended the helper has no reply and is separate. The count is specific to the monitored portion of A and B. I did not claim to exercise all 65 engine APIs through the UI.

Paths inside JSON excerpts use run-relative substitutes. SHA-256 values refer to original bytes. The PNGs are original captures so they may show disposable paths. Inventories are samples, not an atomic filesystem trace. Where two writes were visible I retained the sequence. Polling could miss shorter intermediate states.

## What the delivery reports establish

The reports state that [41 Studio tests](../../../out/V3_0_STUDIO_REPORT.md#L15), [72 engine tests and an 18-point check](../../../out/V3_0_ENGINE_REPORT.md#L8) passed. I did not rerun native test builds. Passing those suites can coexist with these failures. They test individual paths and selected screen states. The product decision requires the actual GUI, helper contract, revision and delivered bytes to agree.

The [reported three-domain acceptance](../../../out/V3_0_ENGINE_REPORT.md#L33) has three coverage gaps. The [electronics fixture](../../../engine/crates/solid-cli/tests/v30_multidomain.rs#L178) builds a named STL instead of the required pure STEP. The [mechanical fixture](../../../engine/crates/solid-cli/tests/v30_multidomain.rs#L342) embeds CNC, SLS and FDM in part names. The [robot test](../../../engine/crates/solid-cli/tests/v30_multidomain.rs#L453) returns successfully if its expected URDF is absent. This does not show that the upstream robot test was skipped. It shows that its pass count alone cannot establish coverage. Require neutral names, mandatory fixtures and a failing test when a required input is unavailable.

### Audit of the eight Studio hardening claims

| [Reported item](../../../out/V3_0_STUDIO_REPORT.md#L54) | Result in the running app |
|---|---|
| 1 · Save failure preserves work | **Partial.** Filesystem failure [081](frames/081.png) kept the project open. Engine rejection A12 still closed it [103](frames/103.png). |
| 2 · Export verifies revision and bytes | **Blocked.** The request contains batch and revision. The engine reads no revision field here, and 5,000 was certified against a 1,000-unit pack [589](frames/589.png). |
| 3 · Strict dispatch schema and rejection handling | **Contradicted.** Compare the real tool schema and B16, B138 and E16. All three volume rejections appear accepted. |
| 4 · Dirty, undo and close guard | **Partial.** Some process changes undo [063](frames/063.png). Unlock does not [043](frames/043.png), Discard retains a quantity [078](frames/078.png) and a click behind the modal changes the model [080](frames/080.png). |
| 5 · Negation-safe parser | **Contradicted for quantity.** Two prompts were safe [112](frames/112.png) [113](frames/113.png). `不允许改成5000台` changed the batch [114](frames/114.png). This did not demonstrate an unintended physical dispatch. |
| 6 · Cancel stale workers and reject old epochs | **Code present, partly unverified.** [octos_bridge.rs:195](../../../studio/src/octos_bridge.rs#L195) filters old events. Existing messages leaked across projects [434](frames/434.png). That is distinct from an old reply arriving late. External child cancellation was not tested. |
| 7 · Preview digest and formal release guard | **Partial.** Draft status and local identifiers exist. Confirm All clears the effective clash guard [418](frames/418.png) [419](frames/419.png). Preview file reuse issued old geometry [F07](frames/F07.png). |
| 8 · Strict manifest ownership | **Partial.** UI sidecars and verbatim Save As exist. A copied identity, local creation before the helper and failed engine saves remain. Separate competing writers own the release manifests. |

The test for banned product identifiers does not detect numerical assumptions. For example, [v3_engine.rs:1009](../../../studio/src/v3_engine.rs#L1009) sets snap force and drift from the compensation flag. The [plain-block control](04-engineering.md) shows the user-facing consequence.

### Tool contract differences

I compared request keys to the tools advertised by this exact release. An extra key may be accepted as an alias. The strongest evidence is a different returned value or ignored action.

| Request | Sent by Studio | Advertised or consumed | Evidence |
|---|---|---|---|
| Save | `project_dir`, `batch_qty`, `revision` | Active session, optional `snapshot_label` | A9, A12, B37 all failed |
| STEP import | `step_path` | `path` | B60, plus [separate STEP paths](06-inputs.md) |
| DFM | `part_id` plus the whole input file | No part selector in the advertised schema | B119 and B123 modified the same four solids |
| Process advisor | `first_batch` | `initial_batch` | B5, B20, B102 used 100 |
| Load and sizing | `load_kg` | `load_n` | A232 and A250 returned the same force despite 1 and 20 kg |
| Datum | `datums_locked` | `spatial_pins` | A258 and later requests lack the actual pins |
| Fit, yield and motion | `runs`, `compensated` or `mode` | The yield tool exposes `trials` and `seed`. Contact has its own inputs. | A265–268, B47–53 |
| Export | `revision` | `unit_overrides` for assignment changes | A287, B136–137. No observed Studio process export supplied overrides. |
| Dispatch | `printer_id`, `plate_job_path`, `dry_run` | `printer_profile`, `mode` and the path | B13, B15, B16, B138 |

### Design review

The [31 LD designs](../../ux/LD_UX_SCORECARD.md#L5) have a documented 96–100 design score. The [PRD rubric](../../product/PRD_AND_ADR.md#L440) describes design signoff. I did not transfer those scores to the executable or invent a new designer score. The viewer pairs each reference with actual frames. Later ADRs may supersede part of an earlier reference.

- **Focus, hierarchy and visual space.** Docking and model manipulation are strong at 1440 × 900. Both docks leave about 56% of the width to the center. Overlapping approval states and duplicated primary actions make it difficult to identify which value governs the next step.
- **Legibility and disclosure.** At normal size, compare the physical model and paper preview [342](frames/342.png). At reduced size, controls leave the canvas [515](frames/515.png) and the chart fails. A case-sensitive check of the ten terms named in the Studio report found `OCCT` in visible, positive-area semantic labels at [002](frames/002.png) [530](frames/530.png) [531](frames/531.png). These are failure states outside the six supplied success screenshots. Rendered canvas text can be absent from the semantic tree. The accessibility lint flagged eight unnamed actions at 034 and six at 137 and 197. A clean lint at 047 did not predict the narrow-window failure.
- **Interaction fidelity.** The design expects one trusted result across the view, side panel, timeline and output. The [wrong-row case](02-decisions.md), [misrouted main buttons](04-engineering.md) and [file comparisons](05-delivery.md) fail that check. A screenshot-only acceptance test misses all three.
- **Limits.** This is a functional and visual walkthrough. I did not measure every contrast pair, benchmark frame rate, test every font and display scale or carry out a moderated comprehension study.

### Checking this report

[findings.csv](findings.csv) and the [interactive register](walkthrough.html#issues) use the same IDs. I verified the viewer locally in headless Chrome, including screen and ADR navigation, the issue filter, an engine reply, design comparison, image zoom and direct evidence links. I checked layout widths from 320 to 1440 px. These browser checks concern this report. The Studio captures came from the desktop executable.

## Reproduce and inspect

From this review directory, on a matching macOS host with the installed Relax runner and Makepad Remote sources, the following commands run independently. No network access or compilation step is required. The first command verifies the recorded evidence without launching Studio.

```sh
python3 -B verify.py
python3 -B harness/replay.py stock
python3 -B harness/replay.py mechanical
python3 -B harness/replay.py electronics --occt-libs /path/to/existing/occt-libraries
python3 -B harness/replay.py startup
python3 -B harness/replay.py after-startup
python3 -B harness/replay.py dimensions
python3 -B harness/replay.py fdm-controls
```

[replay.py](harness/replay.py) uses the existing `~/.local/bin/relax`, `~/.local/share/relax-std` and the matching Makepad checkout `0a20972/libs/remote`. Local paths can be specified with `RELAX_BIN`, `RELAX_STD` and `MAKEPAD_REMOTE_LIB`. Each recipe creates a private temporary directory, prints its path and preserves its own outputs for inspection. The runner receives an app PID from the process it spawns. [main.rs](harness/main.rs) sends Quit to that child and reaps it. Its `start`, `connect` and `stop` actions are per session. Machine outputs are for offline review only.

- **Stock** copies `bin`, `projects` and the fallback `out/samples`. The original C run copied the complete `out` tree too. To test C612–613, start a clean private copy with no drone or robot library. A visible resolution error should be the default for every missing project asset.
- **Mechanical and electronics** replay the primary command ranges 429–466 and 532–552 from [actions.json](actions.json). They regenerate the anonymous inputs with [fixtures.py](fixtures.py) and [electronics.py](electronics.py). The [OCCT wrapper](harness/occt.sh) scopes the dynamic library path to the existing helper. The initial host had no matching `libTKDESTEP.8.0.dylib`. For the retest I temporarily extracted the prebuilt arm64 Tahoe Open CASCADE 8.0.2, TBB, FreeType, Fontconfig, Brotli and libpng libraries from checksum-verified Homebrew bottles. Versions, URLs and SHA-256 values are in `artifacts.json → bottles`. Nothing was installed globally. Omit the flag if matching libraries already resolve on the host.
- **Startup, after-startup, dimensions and fdm-controls** run the switch combinations and the paired controls in [chapter 7](07-startup.md). The captured changes are polling samples. The `measurements` folder in the last recipe contains transient bytes for the known test bar. Run `python3 -B harness/measure.py` with those file paths to read their spans. A new run can have different project suffixes, timings and final writer order.
- **Additional engine control** uses `python3 -B control.py /path/to/solid-mcp /path/to/qa/m03.stl /new/temporary/directory`. It sends the mechanical mesh and explicit assignments to the same engine without Studio. These tests show which file generators can run independently. They do not count as a Studio pass.

### Main run setup and deliberate fault cases

The longest robot export took about nine minutes. I waited for the actual response and resampled the directory. The [interactive action ledger](actions.json) records the commands for the full operator-driven journey. It is not a deterministic single-script replay. The following external setup steps matter.

1. A used cloned projects, the drone STL and a copy of the matching local `dorobot/aisle-studio/data/adora_nano` library under `refs/adora_nano`. The 138 matching files supplied the meshes absent from the portable briefs. A and B also used `dz-gdb_2026-12-4.stp` from the supplied briefs. B had no projects at startup. B402 used a supplied rod-tolerance plate 3MF with a shorter filename.
2. At A081 I obstructed `studio_ui.json.tmp` in the **private** project, then removed the obstruction before retry. At B496 I moved the private `part_stl` delivery folder aside and put a file in its place to force a write failure, then restored it. At A600–602 only, the launch wrapper excluded `osascript` from PATH.
3. At B594–598 I created a second `e04.step` with a changed lid coordinate (22.2 to 23.2 mm), the same basename, byte length and modification time. I then advanced only the timestamp by five seconds. The OCCT inspector and both cache entries are retained in [artifacts.json](artifacts.json).
4. The main operator used `!` for semantic clicks, `+` for a settled tree and screenshot, `@` for a capture, `?` for a query and `~` for a delay in milliseconds. The [inventory helper](harness/pack.py) samples the private app folder. The recorded wait times, local paths, transient timings and helper log IDs should not be compared as stable product data.
5. The review excludes pre-existing screenshots from its 650-frame count. The adjacent LD design references are labeled separately. The [integrity check](verify.py) verifies original image bytes, counts, links, key comparisons and the initial project hashes. It reads data only.
