//! Versioned stdio endpoint for the Studio JIT repair worker. The worker
//! receives geometry only. It never opens a project or commits a repair.
use solid_geometry::repair::{repair_mesh, RepairOptions};
use solid_geometry::Triangle;
use std::io::{self, BufRead, Write};

fn main() -> io::Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut lines = io::stdin().lock().lines();
    if lines.next().transpose()?.as_deref() != Some("solid-repair/1") {
        return Err(io::Error::other("unsupported repair protocol"));
    }
    writeln!(out, "solid-repair/1")?;
    out.flush()?;
    for line in lines {
        let (id, options, mesh): (u64, RepairOptions, Vec<Triangle>) =
            serde_json::from_str(&line?).map_err(io::Error::other)?;
        let result = repair_mesh(&mesh, options);
        serde_json::to_writer(&mut out, &(id, result)).map_err(io::Error::other)?;
        writeln!(out)?;
        out.flush()?;
    }
    Ok(())
}
