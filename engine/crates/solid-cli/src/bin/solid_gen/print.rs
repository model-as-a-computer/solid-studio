use clap::Subcommand;
use solid_cli::EngineSession;
use std::path::PathBuf;
#[derive(Subcommand)]
pub(super) enum PrintSubcommand {
    /// List virtual 3D printers and AMS trays
    Devices {
        #[arg(long, default_value_t = true)]
        include_virtual: bool,
        #[arg(long)]
        json: bool,
    },
    /// Nest selected members on a full-scale review plate
    Slice {
        /// Load a CAD file or STL directory. Required unless a sample is selected.
        #[arg(
            long,
            required_unless_present = "template",
            conflicts_with = "template"
        )]
        path: Option<PathBuf>,
        /// Explicit opt-in to the Adora example plate.
        #[arg(long, value_parser = ["adora_nano"])]
        template: Option<String>,
        #[arg(long, value_enum, default_value = "mm")]
        stl_unit: super::assembly_args::LengthUnit,
        #[arg(long = "part")]
        parts: Vec<String>,
        #[arg(long, default_value = "bambu_x1c_virtual")]
        printer: String,
        #[arg(long, default_value = "PETG")]
        material: String,
        #[arg(long, default_value_t = 0.20)]
        layer_height: f64,
        #[arg(long)]
        out: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Review an issued .gcode.3mf with Fab in a process-local virtual session
    Start {
        #[arg(long, default_value = "bambu_x1c_virtual")]
        printer: String,
        #[arg(long)]
        job: String,
        #[arg(long)]
        manifest_sha256: Option<String>,
        #[arg(long)]
        revision: Option<String>,
        #[arg(long, default_value_t = 1)]
        tray: usize,
        #[arg(long)]
        confirmed: bool,
        #[arg(long)]
        json: bool,
    },
    /// Query or simulate-control a printer (status | advance_sim | pause | resume | stop)
    Status {
        #[arg(long, default_value = "bambu_x1c_virtual")]
        printer: String,
        #[arg(long, default_value = "status")]
        action: String,
        #[arg(long)]
        target_layer: Option<u32>,
        #[arg(long)]
        json: bool,
    },
}

pub(super) fn handle_print_cmd(
    session: &mut EngineSession,
    action: PrintSubcommand,
) -> Result<(), String> {
    match action {
        PrintSubcommand::Devices {
            include_virtual,
            json,
        } => {
            let devs = session.printer_list_devices(include_virtual);
            if json {
                println!("{}", serde_json::to_string_pretty(&devs).unwrap());
            } else {
                println!("=== Direct 3D Print Bay Devices ({}) ===", devs.len());
                for d in &devs {
                    println!(
                        "  [{}] {} | {} | bed={}×{}×{} mm | state={} | trays={}",
                        d.printer_id,
                        d.name,
                        d.protocol,
                        d.bed_mm[0],
                        d.bed_mm[1],
                        d.bed_mm[2],
                        d.state,
                        d.ams_trays.len()
                    );
                }
            }
            Ok(())
        }
        PrintSubcommand::Slice {
            path,
            template,
            stl_unit,
            parts,
            printer,
            material,
            layer_height,
            out,
            json,
        } => {
            let out_pb = out
                .map(PathBuf::from)
                .unwrap_or_else(solid_deliver::print_bay::default_print_bay_out_dir);
            if let Some(input) = path {
                session.cad_load_assembly_units(
                    &input,
                    200,
                    Some(&out_pb.join("assembly_cache")),
                    None,
                    stl_unit.millimetres(),
                )?;
            } else if let Some(template) = template {
                *session =
                    EngineSession::from_template(&template, "", None).map_err(|e| e.to_string())?;
            }
            let mf = session
                .printer_slice_plate(
                    (!parts.is_empty()).then_some(parts.as_slice()),
                    &printer,
                    &material,
                    layer_height,
                    Some(&out_pb),
                )
                .map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&mf).unwrap());
            } else {
                println!(
                    "=== Sliced {} Parts onto {}×{}×{} mm PEI Bed ({} layers @ {:.2} mm) ===",
                    mf.part_count,
                    mf.bed_mm[0],
                    mf.bed_mm[1],
                    mf.bed_mm[2],
                    mf.total_layers,
                    mf.layer_height_mm
                );
                println!(
                    "Filament : {:.1} g {} (¥{:.0}) | Est Time: {} ({} min) | Overhangs: {} | First Layer OK: {}",
                    mf.filament_grams,
                    mf.material,
                    mf.filament_cost_cny,
                    mf.estimated_time_label,
                    mf.estimated_time_min,
                    mf.overhang_warnings,
                    mf.first_layer_ok
                );
                println!(
                    "Package  : {} ({} B, sha256={}..)",
                    mf.gcode_3mf_path,
                    mf.gcode_3mf_size_bytes,
                    solid_domain::prefix(&mf.gcode_3mf_sha256, 12)
                );
                println!(
                    "Preview  : {} ({} tris, {} B, sha256={}..)",
                    mf.preview_meshbin_path,
                    mf.total_triangles,
                    mf.preview_meshbin_size_bytes,
                    solid_domain::prefix(&mf.preview_meshbin_sha256, 12)
                );
            }
            Ok(())
        }
        PrintSubcommand::Start {
            manifest_sha256,
            revision,
            printer,
            job,
            tray,
            confirmed,
            json,
        } => {
            let st = session
                .printer_send_and_start(
                    &printer,
                    &job,
                    tray,
                    confirmed,
                    manifest_sha256.as_deref().zip(revision.as_deref()),
                )
                .map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&st).unwrap());
            } else {
                println!(
                    "[{}] {} | {} | Layer {}/{} | Nozzle {:.0}/{:.0}°C Bed {:.0}/{:.0}°C",
                    st.printer_id,
                    st.state,
                    st.message,
                    st.current_layer,
                    st.total_layers,
                    st.nozzle_current_c,
                    st.nozzle_target_c,
                    st.bed_current_c,
                    st.bed_target_c
                );
            }
            Ok(())
        }
        PrintSubcommand::Status {
            printer,
            action: act,
            target_layer,
            json,
        } => {
            let st = session
                .printer_control_status(&printer, &act, target_layer)
                .map_err(|e| e.to_string())?;
            if json {
                println!("{}", serde_json::to_string_pretty(&st).unwrap());
            } else {
                println!(
                    "[{}] {} | Layer {}/{} ({:.1}%) | {}",
                    st.printer_id,
                    st.state,
                    st.current_layer,
                    st.total_layers,
                    st.progress_pct,
                    st.message
                );
            }
            Ok(())
        }
    }
}
