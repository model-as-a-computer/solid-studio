//! Passive discovery. Do not run an application just because Studio opens
//! a report. The batch runner probes the tools inside the selected shell
//! only on an explicit request for a fresh volume calculation.
use super::*;

fn executable(p: &Path) -> bool {
    if !p.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        p.metadata().is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        true
    }
}
fn bundle(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == "app")
        && p.join("Contents/Info.plist").is_file()
        && std::fs::read_dir(p.join("Contents/MacOS"))
            .is_ok_and(|items| items.flatten().any(|item| executable(&item.path())))
}
fn search() -> Option<PathBuf> {
    let mut found = Vec::new();
    let mut roots = vec![PathBuf::from("/Applications")];
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(PathBuf::from(home).join("Applications"));
    }
    for d in roots {
        if let Ok(items) = std::fs::read_dir(d) {
            for item in items.flatten() {
                if item.file_name().to_string_lossy().starts_with("OpenFOAM") && bundle(&item.path()) {
                    found.push(item.path())
                }
            }
        }
    }
    found
        .into_iter()
        .max_by_key(|p| p.file_name().unwrap_or_default().to_os_string())
}

fn configured(key: &str, default: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
    match std::env::var_os(key) {
        Some(p) => std::path::absolute(p).ok(),
        None => default(),
    }
}
fn compiled(p: &Path) -> bool {
    use std::io::Read;
    if !p.is_file() {
        return false;
    }
    let mut head = [0u8; 32];
    if std::fs::File::open(p)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_err()
    {
        return false;
    }
    let word = |i: usize| u32::from_le_bytes(head[i..i + 4].try_into().unwrap());
    // Native 64-bit arm64 dynamic library, or a universal macOS image
    // containing an arm64 slice. Symbol and ABI checks occur at load time.
    if word(0) == 0xfeedfacf {
        return word(4) == 0x0100000c && word(12) == 6;
    }
    if [0xcafebabe_u32.to_be_bytes(), 0xcafebabf_u32.to_be_bytes()].contains(&head[..4].try_into().unwrap()) {
        return std::process::Command::new("/usr/bin/lipo")
            .arg(p)
            .args(["-verify_arch", "arm64"])
            .output()
            .is_ok_and(|o| o.status.success());
    }
    false
}

pub(super) fn detect() -> NativeOpenFoamEnv {
    let app = configured("SOLID_FOAM_APP", search).filter(|p| bundle(p));
    let cli = configured("SOLID_FOAM_CLI", || {
        ["/opt/homebrew/bin/openfoam", "/usr/local/bin/openfoam"]
            .into_iter()
            .map(PathBuf::from)
            .find(|p| executable(p))
    })
    .filter(|p| executable(p));
    let plugin = configured("SOLID_OPENFOAM_PLUGIN", || {
        Some(reference::assets().join("build/libsolidCrossWLFTait.dylib"))
    })
    .filter(|p| compiled(p));
    let issue = if app.is_none() {
        "missing_openfoam_app"
    } else if cli.is_none() {
        "missing_executable_cli"
    } else if plugin.is_none() {
        "missing_prebuilt_arm64_dylib"
    } else {
        "configured_not_executed"
    };
    let display = |p: PathBuf| p.display().to_string();
    NativeOpenFoamEnv {
        available: app.is_some() && cli.is_some() && plugin.is_some(),
        detection: issue.into(),
        zero_docker: true,
        openfoam_app_path: app.map(display),
        // A bundle file name is not a solver version.
        openfoam_version: None,
        openfoam_cli_path: cli.map(display),
        wmake_plugin_compiled: plugin.is_some(),
        wmake_plugin_path: plugin.map(display),
    }
}

#[test]
fn name_alone_does_not_verify_runtime_or_material_library() {
    let dir = crate::case_directory(&std::env::temp_dir(), "runtime").unwrap();
    let app = dir.join("OpenFOAM.app");
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    let lib = dir.join("libsolidCrossWLFTait.dylib");
    std::fs::write(&lib, b"plain text").unwrap();
    assert!(!bundle(&app));
    assert!(!compiled(&lib));
    assert!(!executable(&app));
    std::fs::remove_dir_all(dir).unwrap();
}
