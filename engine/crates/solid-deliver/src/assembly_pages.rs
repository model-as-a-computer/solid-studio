//! One parent-before-child operation per page, up to three joint views.
//! Both drawings use the same projection as Studio, with separate layers.
use super::{load_tri_mesh_mm, projection_form::SIDE, AssemblyGraph, Forms, PdfCanvas};
use solid_ingest::assembly::guide::{Entry, Plan};
use std::path::Path;

const INK: [f64; 3] = [0.07, 0.12, 0.2];
const BLUE: [f64; 3] = [0.06, 0.30, 0.67];
const TEAL: [f64; 3] = [0.03, 0.46, 0.43];
const AMBER: [f64; 3] = [0.86, 0.37, 0.02];

fn line(pdf: &mut PdfCanvas, x: f64, y: f64, width: f64, size: f64, color: [f64; 3], text: &str) {
    let width_scale = 1.65 * width / text.chars().count().max(1) as f64;
    pdf.text(x, y, size.min(width_scale), true, color, text);
}

fn caption(pdf: &mut PdfCanvas, entry: &Entry, x: f64, y: f64) {
    let row = |p: &mut PdfCanvas, k: f64, c, s: &str| line(p, x, y + 143. - 16. * k, 152., 8.2, c, s);
    if let Some(j) = &entry.joint {
        row(pdf, 0., TEAL, &format!("Parent  {}", j.parent));
        row(pdf, 1., BLUE, &format!("Child   {}", entry.link));
        row(
            pdf,
            2.,
            INK,
            &format!(
                "{}   /   after {:02}",
                j.kind,
                entry.parent_operation.unwrap_or(0)
            ),
        );
        let [x, y, z] = j.pivot_mm;
        row(pdf, 3., INK, "Pivot in assembly (mm)");
        row(pdf, 4., INK, &format!("{x:.3}   {y:.3}   {z:.3}"));
        if let Some([a, b, c]) = j.axis_world {
            row(pdf, 5., INK, &format!("Axis {a:.3}   {b:.3}   {c:.3}"));
        } else {
            let [a, b, c] = j.relative_rpy_deg;
            row(pdf, 5., INK, &format!("RPY {a:.1}   {b:.1}   {c:.1} deg"));
        }
        let instruction = if j.coupled {
            "Coupled motion - review".into()
        } else if j.kind == "fixed" {
            "Check fixed transform".into()
        } else if j.kind == "continuous" {
            "Check free rotation".into()
        } else if let Some([a, b]) = j.travel {
            format!("{a:.3} to {b:.3} {}", j.units)
        } else {
            "Verify missing limits".into()
        };
        row(pdf, 6., INK, &instruction);
        if entry.members.is_empty() {
            row(pdf, 7., AMBER, "Frame only - no part");
        } else if j.parent_members.is_empty() {
            row(pdf, 7., AMBER, "Parent is a reference frame");
        } else {
            row(pdf, 7., INK, "Check alignment at zero");
        }
    } else {
        row(pdf, 0., BLUE, &entry.link);
        row(pdf, 2., INK, "Establish the base frame.");
        row(pdf, 3., INK, "Check origin and orientation.");
        if entry.members.is_empty() {
            row(pdf, 4., AMBER, "Frame only - no part");
        }
    }
}

pub(super) fn add(
    asm: &AssemblyGraph,
    plan: &Plan,
    pages: &mut Vec<PdfCanvas>,
    forms: &mut Forms,
) -> Result<(), String> {
    for i in 0..plan.extra_pages() {
        let mut pdf = PdfCanvas::new(595.28, 841.89);
        pdf.stream.push_str(&format!("\n{}\n", plan.operation_tag(i)?));
        pdf.rect(22., 22., 551., 797., 0.8, INK, None);
        pdf.text(
            41.,
            791.,
            13.,
            true,
            BLUE,
            &format!("ASSEMBLY ORDER   /   {:02} of {:02}", i + 1, plan.extra_pages()),
        );
        pdf.text(41.,771.,8.4,false,INK,"URDF at zero. Check the parent frame before the child.   Teal = parent   /   Blue = child   /   Orange = pivot");
        for (r, item) in plan.operations[i].iter().enumerate() {
            let y = 555. - 227. * r as f64;
            let title = if let Some(j) = &item.joint {
                format!("{}    /    {} -> {}", j.name, j.parent, item.link)
            } else {
                format!("Base    /    {}", item.link)
            };
            line(&mut pdf, 43., y + 185., 500., 9.8, INK, &title);
            caption(&mut pdf, item, 403., y);
            let view = item.project(|id| {
                let p = asm
                    .parts
                    .iter()
                    .find(|p| p.part_id == id)
                    .ok_or_else(|| format!("Missing link geometry {id}"))?;
                Ok(load_tri_mesh_mm(Path::new(&p.meshbin_path))?
                    .tris
                    .into_iter()
                    .map(|t| t.map(|p| p.map(|v| v as f32)))
                    .collect())
            })?;
            if let Some(view) = view {
                for x in [43., 222.] {
                    pdf.rect(x, y, SIDE, SIDE, 0.45, [0.72, 0.78, 0.84], None);
                }
                for (d, color) in [(view.parent.as_ref(), TEAL), (view.child.as_ref(), BLUE)] {
                    let Some(layer) = d else { continue };
                    let index = forms.register(
                        layer.overview.iter().map(|(a, b)| {
                            [
                                SIDE * a[0] as f64,
                                SIDE * (1. - a[1] as f64),
                                SIDE * b[0] as f64,
                                SIDE * (1. - b[1] as f64),
                            ]
                        }),
                        SIDE,
                    )?;
                    pdf.place_projection(index, (color, 0.4, false), [43., y], None);
                    pdf.place_projection(index, (color, 0.7, false), [222., y], Some(view.window));
                }
                let [u, v] = view.window.map(f64::from);
                let x0 = (u - 0.125).max(0.);
                let y0 = (1. - v - 0.125).max(0.);
                pdf.rect(
                    43. + SIDE * x0,
                    y + SIDE * y0,
                    SIDE * ((u + 0.125).min(1.) - x0),
                    SIDE * ((1.125 - v).min(1.) - y0),
                    1.,
                    AMBER,
                    None,
                );
                if item.joint.is_some() {
                    for (x, cy) in [
                        (43. + SIDE * u, y + SIDE * (1. - v)),
                        (222. + SIDE * 0.5, y + SIDE * 0.5),
                    ] {
                        pdf.line(x - 4., cy, x + 4., cy, 1.1, AMBER, None);
                        pdf.line(x, cy - 4., x, cy + 4., 1.1, AMBER, None);
                    }
                }
                line(
                    &mut pdf,
                    403.,
                    y + 9.,
                    145.,
                    8.4,
                    BLUE,
                    &format!("{}   /   4x   /   {:.2} mm", view.plane, view.field_mm),
                );
            } else {
                pdf.text(
                    44.,
                    y + 75.,
                    9.,
                    true,
                    AMBER,
                    "No visuals on these frames. Check the URDF transform.",
                );
            }
        }
        pdf.line(40., 75., 553., 75., 0.55, INK, None);
        pdf.text(
            41.,
            54.,
            8.0,
            false,
            INK,
            "Dependency order only. Verify insertion paths, access, retention and torque before work.",
        );
        pages.push(pdf);
    }
    Ok(())
}
