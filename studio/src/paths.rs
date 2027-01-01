//! Portable path resolution & self-contained font embedding for `solid-studio` v2.0.
//!
//! Zero hardcoded user home paths or product names:
//! - Resolves `SOLIDWORKS_HOME` across `SOLIDWORKS_HOME` env, executable-relative dirs
//!   (`<exe_dir>/..` and `<exe_dir>/../..`), `$HOME/home/solidworks`, and `$HOME/solidworks`.
//! - Embeds `makepad_widgets` System fonts & icons directly into `Cx::dependencies` so a single
//!   copied `arm64` binary runs on any Apple Silicon Mac with zero missing fonts or PNG stand-ins.

use makepad_widgets::Cx;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// Resolve the user's `HOME` directory cleanly without hardcoded usernames.
pub fn user_home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

/// Only user-entered paths use the interactive home. Automatic discovery,
/// tool selection and test state keep their private runtime roots.
pub fn input_home() -> Option<PathBuf> {
    std::env::var_os("SOLID_INPUT_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(user_home)
}

/// Inputs supplied by the file picker still have to resolve to the same file
/// on resubmission. Only the workspace token is special. There is no shell
/// expansion and this cannot turn an absolute suffix into another root.
const WORKSPACE: &str = "$SOLIDWORKS_HOME";

pub fn document_input(path: &Path) -> String {
    if std::env::var_os("SOLID_ISOLATED_WORKSPACE").is_some() {
        if let Ok(relative) = path.strip_prefix(solidworks_home()) {
            return Path::new(WORKSPACE).join(relative).display().to_string();
        }
    }
    path.display().to_string()
}

pub fn workspace_input(text: &str) -> Option<PathBuf> {
    let relative = Path::new(text).strip_prefix(WORKSPACE).ok()?;
    if !relative.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
        return None;
    }
    Some(solidworks_home().join(relative))
}

pub fn diagnostic(message: &str) -> String {
    if std::env::var_os("SOLID_ISOLATED_WORKSPACE").is_some() {
        if let Some(root) = solidworks_home().to_str().filter(|s| !s.is_empty()) {
            let prefix = format!("{root}{}", std::path::MAIN_SEPARATOR);
            return message.replace(&prefix, &format!("{WORKSPACE}/"));
        }
    }
    message.to_owned()
}

/// Keep disposable capture roots out of screenshots. Interactive launches
/// still show the full output path for copying into a file manager.
pub fn output_location(path: &std::path::Path) -> String {
    if std::env::var_os("SOLID_ISOLATED_WORKSPACE").is_some() {
        if let Ok(relative) = path.strip_prefix(solidworks_home()) {
            return format!("隔离工作区 · {}", relative.display());
        }
    }
    path.display().to_string()
}

pub fn project_location() -> String {
    if std::env::var_os("SOLID_ISOLATED_WORKSPACE").is_some() {
        return "隔离工作区 · projects/".into();
    }
    let root = projects_root();
    if let Some(home) = input_home() {
        if let Ok(tail) = root.strip_prefix(home) {
            return format!("~/{}", tail.display());
        }
    }
    root.display().to_string()
}

fn looks_like_workspace_root(dir: &Path) -> bool {
    dir.join("projects").is_dir()
        || dir.join("out/moldflow_3d").is_dir()
        || dir.join("out/print_bay").is_dir()
        || dir.join("docs/product/PRD_AND_ADR.md").is_file()
}

/// Resolve the studio workspace root in strict portability order:
/// 1. `SOLIDWORKS_HOME` environment variable
/// 2. `<exe_dir>/..` (e.g. `<root>/bin/solid-studio`)
/// 3. `<exe_dir>/../..` (e.g. `<root>/out/bin/solid-studio`)
/// 4. `$HOME/home/solidworks`
/// 5. `$HOME/solidworks`
/// 6. Fallback to `$HOME/solidworks` or current directory
pub fn solidworks_home() -> PathBuf {
    if let Some(env_val) = std::env::var_os("SOLIDWORKS_HOME").filter(|s| !s.is_empty()) {
        let p = PathBuf::from(env_val);
        if p.exists() || p.parent().is_some_and(Path::exists) {
            return p;
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            if let Some(parent1) = exe_dir.parent() {
                if looks_like_workspace_root(parent1) {
                    return parent1.to_path_buf();
                }
                if let Some(parent2) = parent1.parent() {
                    if looks_like_workspace_root(parent2) {
                        return parent2.to_path_buf();
                    }
                }
            }
        }
    }

    if let Some(home) = user_home() {
        let local_mac = home.join("home/solidworks");
        if local_mac.is_dir() {
            return local_mac;
        }
        let studio_mac = home.join("solidworks");
        if studio_mac.is_dir() {
            return studio_mac;
        }
        return studio_mac;
    }

    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub fn projects_root() -> PathBuf {
    solidworks_home().join("projects")
}

pub fn out_dir() -> PathBuf {
    solidworks_home().join("out")
}

pub fn v2_cache_dir() -> PathBuf {
    out_dir().join("v2_cache")
}

pub fn step_cache_dir() -> PathBuf {
    out_dir().join("step_cache")
}

pub fn dfm_exports_dir() -> PathBuf {
    out_dir().join("dfm_exports")
}

pub fn deliverables_dir() -> PathBuf {
    out_dir().join("deliverables")
}

pub fn print_bay_dir() -> PathBuf {
    out_dir().join("print_bay")
}

pub fn atomic_units_out_dir() -> PathBuf {
    out_dir().join("units")
}

fn find_on_path(bin: &str) -> Option<PathBuf> {
    let path_env = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_env) {
        let full = dir.join(bin);
        if full.is_file() {
            return Some(full);
        }
    }
    None
}

/// Auto-discover `solid-mcp` JSON-RPC server binary across portable locations.
pub fn resolve_solid_mcp_bin() -> Option<PathBuf> {
    if let Some(file)=std::env::var_os("SOLID_MCP_CLI").filter(|v|!v.is_empty()) {
        let bin=PathBuf::from(file);
        return bin.is_file().then_some(bin);
    }
    let sw = solidworks_home();
    let mut candidates = vec![
        sw.join("bin/solid-mcp"),
        sw.join("out/bin/solid-mcp"),
        sw.join("engine/target/release/solid-mcp"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.insert(0, dir.join("solid-mcp"));
        }
    }
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .or_else(|| find_on_path("solid-mcp"))
}

/// Auto-discover native Open CASCADE `solid-occt-cli` binary across portable locations.
pub fn resolve_occt_cli_bin() -> Option<PathBuf> {
    if let Some(env_val) = std::env::var_os("SOLID_OCCT_CLI").filter(|s| !s.is_empty()) {
        let p = PathBuf::from(env_val);
        if p.is_file() {
            return Some(p);
        }
    }
    let sw = solidworks_home();
    let mut candidates = vec![
        sw.join("bin/solid-occt-cli"),
        sw.join("out/bin/solid-occt-cli"),
        sw.join("engine/tools/solid-occt-cli/build/solid-occt-cli"),
        sw.join("engine/target/release/solid-occt-cli"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.insert(0, dir.join("solid-occt-cli"));
        }
    }
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .or_else(|| find_on_path("solid-occt-cli"))
}

fn has_agent_config_dir(home: &Path) -> bool {
    home.join(".codex").is_dir()
        || home.join(".octos").is_dir()
        || home.join(".gemini").is_dir()
}

fn infer_os_user_homes() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for key in ["USER", "LOGNAME"] {
        if let Ok(user) = std::env::var(key) {
            let u = user.trim();
            if !u.is_empty() && !u.contains(['/', '\\']) {
                #[cfg(target_os = "macos")]
                out.push(PathBuf::from("/Users").join(u));
                #[cfg(all(unix, not(target_os = "macos")))]
                out.push(PathBuf::from("/home").join(u));
            }
        }
    }
    // If launched with an isolated temp `HOME`, a user-installed CLI path like
    // `/Users/<user>/.local/bin/codex` still reveals the real user home.
    for key in ["SOLID_CODEX_CLI", "SOLID_AGY_CLI", "SOLID_OCTOS_CLI"] {
        if let Some(v) = std::env::var_os(key).filter(|s| !s.is_empty()) {
            let p = PathBuf::from(v);
            if let Some(home) = p
                .parent()
                .and_then(Path::parent)
                .and_then(Path::parent)
            {
                if home.is_dir() && !out.iter().any(|existing| existing == home) {
                    out.push(home.to_path_buf());
                }
            }
        }
    }
    out
}

/// Resolve the real user home even inside Relax JIT's or a wrapper script's private `HOME` sandbox.
pub fn resolve_real_home() -> Option<PathBuf> {
    let mut primary: Vec<PathBuf> = Vec::new();
    for key in ["SOLID_REAL_HOME", "SOLID_INPUT_HOME"] {
        if let Some(v) = std::env::var_os(key).filter(|s| !s.is_empty()) {
            let p = PathBuf::from(v);
            if p.is_dir() && !primary.iter().any(|existing| existing == &p) {
                primary.push(p);
            }
        }
    }
    if let Some(h) = user_home().filter(|p| p.is_dir()) {
        if !primary.iter().any(|existing| existing == &h) {
            primary.push(h);
        }
    }
    if let Some(h) = primary.iter().find(|p| has_agent_config_dir(p)) {
        return Some(h.clone());
    }
    for cand in infer_os_user_homes() {
        if cand.is_dir() && has_agent_config_dir(&cand) {
            return Some(cand);
        }
    }
    primary.into_iter().next()
}

fn find_on_agent_path(bin: &str) -> Option<PathBuf> {
    if let Some(path_env) = std::env::var_os("SOLID_CODEX_PATH").filter(|s| !s.is_empty()) {
        for dir in std::env::split_paths(&path_env) {
            let full = dir.join(bin);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    find_on_path(bin)
}

/// Auto-discover `octos` CLI runtime binary across portable locations.
pub fn resolve_octos_bin() -> Option<PathBuf> {
    for key in ["SOLID_OCTOS_CLI", "OCTOS_BIN"] {
        if let Some(env_val) = std::env::var_os(key).filter(|s| !s.is_empty()) {
            let p = PathBuf::from(env_val);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let mut candidates = Vec::new();
    for home in [resolve_real_home(), input_home(), user_home()].into_iter().flatten() {
        candidates.push(home.join(".local/bin/octos"));
        candidates.push(home.join(".octos/bin/octos"));
        candidates.push(home.join(".cargo/bin/octos"));
    }
    candidates.push(PathBuf::from("/opt/homebrew/bin/octos"));
    candidates.push(PathBuf::from("/usr/local/bin/octos"));
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .or_else(|| find_on_agent_path("octos"))
}

/// Auto-discover Google Antigravity `agy` CLI binary across portable locations.
pub fn resolve_agy_bin() -> Option<PathBuf> {
    for key in ["SOLID_AGY_CLI", "AGY_BIN"] {
        if let Some(env_val) = std::env::var_os(key).filter(|s| !s.is_empty()) {
            let p = PathBuf::from(env_val);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let mut candidates = Vec::new();
    for home in [resolve_real_home(), input_home(), user_home()].into_iter().flatten() {
        candidates.push(home.join(".local/bin/agy"));
        candidates.push(home.join(".cargo/bin/agy"));
    }
    candidates.push(PathBuf::from("/opt/homebrew/bin/agy"));
    candidates.push(PathBuf::from("/usr/local/bin/agy"));
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .or_else(|| find_on_agent_path("agy"))
}

/// Auto-discover `codex` CLI binary for the persistent `codex app-server` assistant.
pub fn resolve_codex_bin() -> Option<PathBuf> {
    for key in ["SOLID_CODEX_CLI", "CODEX_BIN"] {
        if let Some(env_val) = std::env::var_os(key).filter(|s| !s.is_empty()) {
            let p = PathBuf::from(env_val);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let mut candidates = Vec::new();
    for home in [resolve_real_home(), input_home(), user_home()].into_iter().flatten() {
        candidates.push(home.join(".local/bin/codex"));
        candidates.push(home.join(".cargo/bin/codex"));
    }
    candidates.push(PathBuf::from("/opt/homebrew/bin/codex"));
    candidates.push(PathBuf::from("/usr/local/bin/codex"));
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .or_else(|| find_on_agent_path("codex"))
}

/// Path for persisted non-credential local agent profile (`runtime`, `model`, `effort`, `mode`).
pub fn agent_profile_path() -> PathBuf {
    solidworks_home().join("agent_profile.json")
}

/// Resolve working directory for Codex assistant tools (source repo root when launched via JIT).
pub fn resolve_codex_cwd() -> PathBuf {
    if let Some(env_val) = std::env::var_os("SOLID_CODEX_CWD").filter(|s| !s.is_empty()) {
        let p = PathBuf::from(env_val);
        if p.is_dir() {
            return p;
        }
    }
    solidworks_home()
}

/// Existing workspace & sibling CAD asset roots in priority order (zero hardcoded model names).
pub fn cad_search_roots() -> Vec<PathBuf> {
    let sw = solidworks_home();
    let mut candidates = vec![
        sw.join("refs"),
        sw.join("samples"),
        sw.join("out/samples"),
    ];
    if let Some(home) = user_home() {
        candidates.push(home.join("home/dorobot/aisle-studio/data"));
        candidates.push(home.join("home/dorobot/robot-assets"));
        candidates.push(home.join("home/dorobot/makepad-urdf-viewer/data"));
    }
    candidates.into_iter().filter(|p| p.is_dir()).collect()
}

/// Discover directly-loadable `.urdf` (validated to have local meshes!), `.stp`/`.step` CAD
/// solids (via native OCCT), and `.stl` assembly files across workspace roots — skipping
/// `.solidproj` orphan archives so every Hub entry opens in 1 click.
pub fn discover_local_cad_files(limit: usize) -> Vec<PathBuf> {
    let sw = solidworks_home();
    let mut urdf_roots = cad_search_roots();
    let step_roots = [sw.join("refs/real_steps"), sw.join("refs"), sw.join("samples")];
    let stl_roots = [sw.join("out/samples"), sw.join("samples")];
    urdf_roots.retain(|p| p.is_dir());
    discover_cad_files_in_roots(&urdf_roots, &step_roots, &stl_roots, limit)
}

/// Core testable CAD discovery engine over explicit URDF, STEP & STL search roots.
pub(crate) fn discover_cad_files_in_roots(
    urdf_roots: &[PathBuf],
    step_roots: &[PathBuf],
    stl_roots: &[PathBuf],
    limit: usize,
) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut seen_names = std::collections::HashSet::new();

    // 1. Walk URDF roots; accept ONLY URDFs whose visual meshes exist locally (`urdf_has_local_meshes`)
    //    and deduplicate by lowercase filename strictly AFTER passing mesh validation!
    for root in urdf_roots {
        if !root.is_dir() {
            continue;
        }
        let mut batch = Vec::new();
        walk_ext_files(root, 4, &["urdf"], limit.saturating_mul(6).max(24), &mut batch);
        batch.sort();
        for p in batch {
            if !crate::cad_loader::urdf_has_local_meshes(&p) {
                continue;
            }
            let fname = p
                .file_name()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !fname.is_empty() && !fname.ends_with(".gcode.3mf") && seen_names.insert(std::fs::canonicalize(&p).unwrap_or_else(|_|p.clone())) {
                out.push(p);
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }

    // 2. Append native `.stp` / `.step` B-Rep CAD files (prioritizing `refs/real_steps/`)
    for root in step_roots {
        if !root.is_dir() {
            continue;
        }
        let mut batch = Vec::new();
        walk_ext_files(root, 2, &["stp", "step"], limit.saturating_mul(3).max(18), &mut batch);
        batch.sort();
        for p in batch {
            let fname = p
                .file_name()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !fname.is_empty() && !fname.ends_with(".gcode.3mf") && seen_names.insert(std::fs::canonicalize(&p).unwrap_or_else(|_|p.clone())) {
                out.push(p);
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }

    // 3. Append directly-loadable sample `.stl` assemblies
    for root in stl_roots {
        if !root.is_dir() {
            continue;
        }
        let mut batch = Vec::new();
        walk_ext_files(root, 2, &["stl","3mf"], limit.saturating_mul(2).max(12), &mut batch);
        batch.sort();
        for p in batch {
            let fname = p
                .file_name()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !fname.is_empty() && !fname.ends_with(".gcode.3mf") && seen_names.insert(std::fs::canonicalize(&p).unwrap_or_else(|_|p.clone())) {
                out.push(p);
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }

    out
}

fn walk_ext_files(
    dir: &Path,
    depth: usize,
    exts: &[&str],
    limit: usize,
    out: &mut Vec<PathBuf>,
) {
    if depth == 0 || out.len() >= limit {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                let lower = ext.to_ascii_lowercase();
                if exts.contains(&lower.as_str()) {
                    out.push(p);
                    if out.len() >= limit {
                        return;
                    }
                }
            }
        } else if p.is_dir() {
            let name = entry.file_name();
            let s = name.to_string_lossy();
            if !s.starts_with('.')
                && !s.ends_with(".solidproj")
                && s != "target"
                && s != "meshes"
            {
                subdirs.push(p);
            }
        }
    }
    subdirs.sort();
    for sub in subdirs {
        walk_ext_files(&sub, depth - 1, exts, limit, out);
        if out.len() >= limit {
            return;
        }
    }
}

/// Keep the resource name and the embedded bytes paired. The staging tool
/// rebases this single include root together with the widget dependency.
pub fn register_embedded_resources(cx: &mut Cx) {
    macro_rules! widget_resource {
        ($name:literal) => {
            (
                concat!("makepad_widgets/resources/", $name),
                include_bytes!(concat!("../../makepad/widgets/resources/", $name)),
            )
        };
    }
    let resources: &[(&str, &'static [u8])] = &[
        widget_resource!("IBMPlexSans-Text.ttf"),
        widget_resource!("IBMPlexSans-SemiBold.ttf"),
        widget_resource!("IBMPlexSans-Italic.ttf"),
        widget_resource!("IBMPlexSans-BoldItalic.ttf"),
        widget_resource!("LiberationMono-Regular.ttf"),
        widget_resource!("fa-solid-900.ttf"),
        widget_resource!("jetbrains_mono_variable.ttf"),
        widget_resource!("NotoSans-Regular.ttf"),
        widget_resource!("Inter.ttf"),
        widget_resource!("NewCMMath-Regular.otf"),
        widget_resource!("RobotoFlex.ttf"),
        widget_resource!("icons/back.svg"),
        widget_resource!("icons/close_left_panel.svg"),
        widget_resource!("icons/icon_dice.svg"),
        widget_resource!("icons/icon_draw.svg"),
        widget_resource!("icons/icon_file.svg"),
        widget_resource!("icons/icon_folder.svg"),
        widget_resource!("icons/icon_image.svg"),
        widget_resource!("icons/icon_layout.svg"),
        widget_resource!("icons/icon_lock_open.svg"),
        widget_resource!("icons/icon_lock_shut.svg"),
        widget_resource!("icons/icon_search.svg"),
        widget_resource!("icons/icon_select.svg"),
        widget_resource!("icons/icon_text.svg"),
        widget_resource!("icons/icon_text_align_justify.svg"),
        widget_resource!("icons/icon_text_align_left.svg"),
        widget_resource!("icons/icon_text_align_right.svg"),
        widget_resource!("icons/icon_typography.svg"),
        widget_resource!("icons/icon_vector.svg"),
        widget_resource!("icons/icon_widget.svg"),
        widget_resource!("icons/note_close.svg"),
        widget_resource!("icons/note_pin.svg"),
        widget_resource!("icons/note_queue.svg"),
        widget_resource!("icons/note_send.svg"),
        widget_resource!("icons/open_left_panel.svg"),
        widget_resource!("icons/sploded.svg"),
        widget_resource!("icons/tab_braces.svg"),
        widget_resource!("icons/tab_brush.svg"),
        widget_resource!("icons/tab_hammer.svg"),
        widget_resource!("icons/tab_list.svg"),
        widget_resource!("icons/tab_motion.svg"),
        widget_resource!("icons/tab_palette.svg"),
        widget_resource!("icons/tab_tree.svg"),
    ];
    for &(dep_path, bytes) in resources {
        cx.provide_dependency(dep_path, Rc::new(bytes.to_vec()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_paths_never_hardcode_builder_username() {
        let src = include_str!("paths.rs");
        let forbidden = concat!("/Users/", "yuechen");
        assert!(!src.contains(forbidden), "paths.rs must be 100% portable");
        let root = solidworks_home();
        assert!(!root.as_os_str().is_empty());
        assert!(projects_root().ends_with("projects"));
    }

    #[test]
    fn discover_cad_files_skips_solidproj_orphans_and_prefers_valid_urdfs() {
        let base = std::env::temp_dir().join("solid_studio_v211_discover_test");
        let _ = std::fs::remove_dir_all(&base);

        // Root 1 simulates a workspace dir containing a .solidproj archive AND a meshless orphan URDF
        let r1 = base.join("root1");
        std::fs::create_dir_all(r1.join("Demo.solidproj/01_brief")).unwrap();
        std::fs::create_dir_all(r1.join("meshless_bot")).unwrap();
        std::fs::write(
            r1.join("Demo.solidproj/01_brief/rover.urdf"),
            r#"<robot name="r"><link name="a"><visual><geometry><mesh filename="meshes/a.stl"/></geometry></visual></link></robot>"#,
        )
        .unwrap();
        std::fs::write(
            r1.join("meshless_bot/empty_bot.urdf"),
            r#"<robot name="e"><link name="a"><visual><geometry><mesh filename="meshes/missing.stl"/></geometry></visual></link></robot>"#,
        )
        .unwrap();
        // Orphan .step inside .solidproj must be skipped; real .stp under real_steps/ MUST be discovered!
        std::fs::write(r1.join("Demo.solidproj/01_brief/orphan_part.step"), "ISO-10303-21;").unwrap();
        let step_root = base.join("real_steps");
        std::fs::create_dir_all(&step_root).unwrap();
        let real_step = step_root.join("housing_shell.stp");
        std::fs::write(&real_step, "ISO-10303-21;").unwrap();

        // Root 2 holds the real valid rover.urdf with its own meshes/
        let r2 = base.join("root2/rover_pkg");
        std::fs::create_dir_all(r2.join("meshes")).unwrap();
        crate::cad_loader::write_synthetic_test_assembly_stl(&r2.join("meshes/a.stl")).unwrap();
        let real_urdf = r2.join("rover.urdf");
        std::fs::write(
            &real_urdf,
            r#"<robot name="r"><link name="a"><visual><geometry><mesh filename="meshes/a.stl"/></geometry></visual></link></robot>"#,
        )
        .unwrap();

        let stl_root = base.join("samples");
        std::fs::create_dir_all(&stl_root).unwrap();
        let sample_stl = stl_root.join("gimbal_demo.stl");
        crate::cad_loader::write_synthetic_test_assembly_stl(&sample_stl).unwrap();

        let found = discover_cad_files_in_roots(
            &[r1, base.join("root2")],
            &[step_root],
            &[stl_root],
            8,
        );
        assert_eq!(found, vec![real_urdf, real_step, sample_stl]);
        let _ = std::fs::remove_dir_all(&base);
    }
}
