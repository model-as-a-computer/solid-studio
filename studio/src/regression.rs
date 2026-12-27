//! Acceptance controls crossing the desktop, workspace, real MCP and archive boundary.
use super::tests::wait_for;
use super::*;
use serde_json::{json, Value};
use solid_geometry::Region;
use std::fs;

fn fixture(name: &str, size: [f32; 3], second_x: Option<f32>) -> PathBuf {
    let mut members = vec![(0., size)];
    if let Some(x) = second_x {
        members.push((x, size));
    }
    component_boxes(name, members)
}

fn component_boxes(name: &str, members: Vec<(f32, [f32; 3])>) -> PathBuf {
    let path = std::env::temp_dir()
        .join(format!("studio-{}-{}", std::process::id(), name))
        .join("part.stl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut bytes = vec![0; 80];
    bytes.extend((members.len() as u32 * 12).to_le_bytes());
    for (x, size) in members {
        for quad in [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [1, 3, 7, 5],
            [3, 2, 6, 7],
            [2, 0, 4, 6],
        ] {
            for tri in [[0, 1, 2], [0, 2, 3]] {
                bytes.extend([0u8; 12]);
                for j in tri {
                    for a in 0..3 {
                        let v = (if a == 0 { x } else { 0. })
                            + if quad[j] & (1 << a) != 0 { size[a] } else { 0. };
                        bytes.extend(v.to_le_bytes());
                    }
                }
                bytes.extend([0u8; 2]);
            }
        }
    }
    fs::write(&path, bytes).unwrap();
    path
}

#[path = "regression/planning.rs"]
mod planning;
#[path = "regression/intake.rs"]
mod intake;
#[path = "regression/launch.rs"]
mod startup;
#[path = "regression/molding.rs"]
mod molding;
#[path = "regression/flow.rs"]
mod flow;
#[path = "regression/cnc.rs"]
mod cnc;
#[path = "regression/printing.rs"]
mod printing;
#[path = "regression/preview.rs"]
mod preview;
#[path = "regression/resin_powder.rs"]
mod resin_powder;
#[path = "regression/structural.rs"]
mod structural;
#[path = "regression/datums.rs"]
mod datums;
#[path = "regression/workspace.rs"]
mod workspace;
#[path = "regression/contact.rs"]
mod contact;
#[path = "regression/fit.rs"]
mod fit;
#[path = "regression/robot.rs"]
mod robot;
#[path = "regression/review.rs"]
mod review;

#[path = "regression/study.rs"]
mod study;
