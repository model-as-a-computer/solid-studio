//! Pin one repair implementation for a whole batch. Studio owns the model,
//! undo log and acceptance checks. Only changed repair code runs out of process.
use crate::mcp_transport::Worker;
use sha2::{Digest, Sha256};
use solid_geometry::repair::{self, RepairOptions, RepairResult, RepairStrategy};
use solid_geometry::Triangle;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

const PROTOCOL: &str = "solid-repair/1";
type Sources = BTreeMap<PathBuf, Vec<u8>>;

#[cfg(test)]
#[path = "kernel_tests.rs"]
mod tests;

#[derive(Clone)]
pub(in crate::state) struct Development {
    overlay: PathBuf,
    source: PathBuf,
    loader: PathBuf,
}

impl Development {
    /// These paths all come from the JIT launcher. Never discover executable
    /// code from the active document, a mesh path or the process working dir.
    pub(in crate::state) fn discover() -> Option<Self> {
        let repo = PathBuf::from(std::env::var_os("SOLID_CODEX_CWD")?);
        if !repo.is_absolute()
            || !repo.join("tools/solid-jit.py").is_file()
            || !repo.join("studio/Cargo.toml").is_file()
        {
            return None;
        }
        let mut dev = Self::runtime()?;
        dev.source = repo.join("shared/solid-geometry/src");
        Some(dev)
    }

    fn runtime() -> Option<Self> {
        let mcp = PathBuf::from(std::env::var_os("SOLID_MCP_CLI")?);
        let overlay = mcp.parent()?.parent()?.to_path_buf();
        let loader = PathBuf::from(std::env::var_os("RELAX_LOADER")?);
        if !loader.is_absolute()
            || !overlay.is_absolute()
            || !overlay.join("inputs/studio/Cargo.toml").is_file()
            || !overlay
                .join("shared/solid-geometry/src/repair_worker.rs")
                .is_file()
        {
            return None;
        }
        Some(Self {
            source: overlay.join("shared/solid-geometry/src"),
            overlay,
            loader,
        })
    }

    fn prepare(&self) -> io::Result<(String, Option<Command>)> {
        let base = self.overlay.join("shared/solid-geometry");
        let files = repair_sources(&self.source)?;
        let mut digest = Sha256::new();
        for (path, data) in &files {
            let name = path
                .to_str()
                .ok_or_else(|| io::Error::other("无效的源码路径"))?;
            digest.update((name.len() as u64).to_le_bytes());
            digest.update(name.as_bytes());
            digest.update((data.len() as u64).to_le_bytes());
            digest.update(data);
        }
        let revision = format!("{:x}", digest.finalize());
        if files == repair_sources(&base.join("src"))? {
            return Ok((revision, None));
        }
        // No writes to the checkout, the UI's source tree or other windows.
        // Keep launcher-provided dependencies and worker protocol fixed.
        let directory = self
            .overlay
            .join("shared")
            .join(format!("repair-{revision}"));
        if !directory.is_dir() {
            self.snapshot(&base, &directory, files)?;
        }
        let mut cmd = Command::new(&self.loader);
        cmd.current_dir(directory)
            .env("CARGO_NET_OFFLINE", "true")
            .env("CARGO_TARGET_DIR", self.overlay.join("repair-target"))
            .args([
                "run",
                "--unattended",
                "solid-geometry",
                "--bin",
                "solid-repair",
            ]);
        Ok((revision, Some(cmd)))
    }

    fn snapshot(&self, base: &Path, directory: &Path, files: Sources) -> io::Result<()> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let staging = directory.with_extension(format!(
            "building-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&staging)?;
        let src = staging.join("src");
        let mut pinned = Sources::new();
        read_modules(&base.join("src"), Path::new(""), &mut pinned)?;
        pinned.retain(|path, _| path != Path::new("repair.rs") && !path.starts_with("repair"));
        // Don't publish a source tree spanning a concurrent save.
        if files != repair_sources(&self.source)? {
            return Err(io::Error::other("修复源码正在变动，请待保存完成后重试"));
        }
        pinned.extend(files);
        for (path, bytes) in pinned {
            let dest = src.join(path);
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::write(dest, bytes)?;
        }
        // A sibling of solid-geometry keeps the same ../../makepad paths.
        // Make it its own workspace, inheriting the launcher's pinned versions.
        let manifest = fs::read_to_string(base.join("Cargo.toml"))?;
        let root = fs::read_to_string(self.overlay.join("Cargo.toml"))?;
        let (_, packages) = root
            .split_once("[workspace.package]")
            .ok_or_else(|| io::Error::other("JIT 工作区缺少版本配置"))?;
        fs::write(
            staging.join("Cargo.toml"),
            format!("{manifest}\n[workspace]\n[workspace.package]{packages}"),
        )?;
        fs::copy(base.join("Cargo.lock"), staging.join("Cargo.lock"))?;
        match fs::rename(&staging, directory) {
            Ok(()) => Ok(()),
            Err(_) if directory.is_dir() => Ok(()), // another job published the same bytes
            Err(e) => Err(e),
        }
    }
}

fn read_modules(root: &Path, relative: &Path, files: &mut Sources) -> io::Result<()> {
    let path = root.join(relative);
    let kind = fs::symlink_metadata(&path)?.file_type();
    if kind.is_symlink() {
        return Err(io::Error::other("修复源码不能使用符号链接"));
    }
    if kind.is_dir() {
        for entry in fs::read_dir(&path)? {
            let entry = entry?;
            if entry.file_type()?.is_dir()
                || entry.path().extension().is_some_and(|ext| ext == "rs")
            {
                read_modules(root, &relative.join(entry.file_name()), files)?;
            }
        }
    } else if kind.is_file() {
        files.insert(relative.to_path_buf(), fs::read(path)?);
    } else {
        return Err(io::Error::other("修复模块必须是普通文件"));
    }
    Ok(())
}

fn repair_sources(root: &Path) -> io::Result<Sources> {
    let mut files = Sources::new();
    read_modules(root, Path::new("repair.rs"), &mut files)?;
    read_modules(root, Path::new("repair"), &mut files)?;
    Ok(files)
}

pub(super) struct Kernel {
    pub(super) version: Option<String>,
    worker: Option<Worker>,
    serial: u64,
}

impl Kernel {
    pub(super) fn open(dev: Option<&Development>, cancel: &AtomicBool) -> Result<Self, String> {
        let mut kernel = Self {
            version: None,
            worker: None,
            serial: 0,
        };
        let Some(dev) = dev else { return Ok(kernel) };
        let (revision, cmd) = dev
            .prepare()
            .map_err(|e| format!("修复内核快照失败，未应用 · {e}"))?;
        let short = &revision[..12];
        let Some(cmd) = cmd else {
            kernel.version = Some(format!("内置 {short}"));
            return Ok(kernel);
        };
        let worker = Worker::spawn(cmd, Arc::new(AtomicU64::new(1)))
            .map_err(|e| format!("无法启动修复内核 {short} · {e}"))?;
        let hello = worker
            .exchange_until(PROTOCOL, Duration::from_secs(90), None, Some(cancel))
            .map_err(|e| format!("修复内核 {short} 加载失败，原模型保留 · {e}"))?;
        if hello.trim() != PROTOCOL {
            return Err("修复内核协议不兼容，原模型保留".into());
        }
        kernel.worker = Some(worker);
        kernel.version = Some(format!("JIT {short}"));
        kernel.smoke_test(cancel)?;
        Ok(kernel)
    }

    fn smoke_test(&mut self, cancel: &AtomicBool) -> Result<(), String> {
        // A reversed face has an exact, zero-displacement repair. Exercise
        // the lazy JIT path before any work on a real mesh.
        let [a, b, c, d] = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let tetra = [[a, b, c], [a, b, d], [a, d, c], [b, c, d]];
        let opts = RepairOptions {
            strategy: RepairStrategy::Precision,
            max_deviation_mm: Some(0.),
            ..Default::default()
        };
        let result = self.run(&tetra, &opts, cancel)??;
        if !result.after.is_watertight || result.deviation.is_none_or(|d| d.upper_bound_mm != 0.) {
            return Err("修复内核自检失败，原模型保留".into());
        }
        Ok(())
    }

    /// Outer errors discard the entire batch. A valid, negative kernel
    /// result is a normal per-part rejection, as with built-in repairs.
    pub(super) fn run(
        &mut self,
        tris: &[Triangle],
        opts: &RepairOptions,
        cancel: &AtomicBool,
    ) -> Result<Result<RepairResult, String>, String> {
        let Some(worker) = &self.worker else {
            return Ok(repair::repair_mesh(tris, opts.clone()));
        };
        opts.validate()?;
        solid_geometry::bounds(tris)?;
        self.serial += 1;
        let msg = serde_json::to_string(&(self.serial, opts, tris)).map_err(|e| e.to_string())?;
        let response = worker
            .exchange_until(&msg, Duration::from_secs(180), None, Some(cancel))
            .map_err(|e| format!("修复内核中断，整批未应用 · {e}"))?;
        let (serial, result): (u64, Result<RepairResult, String>) = serde_json::from_str(&response)
            .map_err(|e| format!("修复内核响应无效，整批未应用 · {e}"))?;
        if serial != self.serial {
            return Err("修复内核响应序号不匹配，整批未应用".into());
        }
        match result {
            Ok(mut candidate) => {
                repair::recheck_repair(tris, opts, &mut candidate)
                    .map_err(|e| format!("新版内核结果复核失败，整批未应用 · {e}"))?;
                Ok(Ok(candidate))
            }
            Err(e) => Ok(Err(e)),
        }
    }
}

pub(in crate::state) fn check(dev: &Development, cancel: &AtomicBool) -> Result<String, String> {
    let mut kernel = Kernel::open(Some(dev), cancel)?;
    if kernel.worker.is_none() {
        kernel.smoke_test(cancel)?;
    }
    kernel
        .version
        .ok_or_else(|| "没有可供检查的 JIT 修复内核".into())
}
