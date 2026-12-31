//! Public wire schemas, in protocol order. Extend the shared parameters once.
use super::*;

fn mold_inputs_schema() -> Value {
    json!({"type":"object","additionalProperties":false,"required":["tool","cavities"],
    "properties":{"tool":{"enum":["Alu7075","P20","Steel718H"]},"cavities":{"type":"integer","minimum":1,"maximum":16},
    "feed":{"type":["object","null"],"description":"Optional gate selection in mesh coordinates. Omitting feed uses the unlocated gate estimate.",
        "additionalProperties":false,"required":["candidate","mesh_sha256","gates"],
        "properties":{"candidate":{"type":"integer","minimum":0,"maximum":3},
            "mesh_sha256":{"type":"string","description":"Digest of the indexed member triangles in mm"},
            "gates":{"type":"array","minItems":2,"maxItems":5,"items":{"type":"object","additionalProperties":false,
                "required":["face","point_mm","diameter_mm","delay_s"],"properties":{
                    "face":{"type":"integer","minimum":0},"point_mm":{"type":"array","minItems":3,"maxItems":3,"items":{"type":"number"}},
                    "diameter_mm":{"type":"number","minimum":0.4,"maximum":8},"delay_s":{"type":"number","minimum":0,"maximum":3}
                }}}}}}})
}

impl McpServer {
    pub fn tool_definitions() -> Value {
        let files = [
            include_str!("catalog/design.json"),
            include_str!("catalog/projects.json"),
            include_str!("catalog/devices.json"),
            include_str!("catalog/assembly.json"),
            include_str!("catalog/manufacturing.json"),
            include_str!("catalog/analysis.json"),
            include_str!("catalog/production.json"),
            include_str!("catalog/fit.json"),
            include_str!("catalog/kernels.json"),
        ];
        let mut definitions = Vec::new();
        for file in files {
            let group: Vec<Value> = serde_json::from_str(file).expect("Invalid bundled MCP schema");
            definitions.extend(group);
        }
        let mut tools = Value::Array(definitions);
        for tool in tools.as_array_mut().unwrap() {
            let name = tool["name"].as_str().unwrap_or("").to_string();
            if matches!(
                name.as_str(),
                "mold_simulate_packing_cooling" | "mold_simulate_warpage_fea"
            ) {
                tool["inputSchema"]["properties"]["mold_inputs"] = mold_inputs_schema();
            }
            if matches!(name.as_str(), "fea_analyze_load" | "fea_compare_materials") {
                load::schema(
                    &mut tool["inputSchema"]["properties"],
                    name == "fea_compare_materials",
                );
            }
            if name == "fea_size_wall_anisotropic" {
                tool["inputSchema"]["properties"]["mechanical"] = json!({"type":"object","required":["boundary","materials"],
                    "description":"Boundary with scenario, force_axis, fixed and loaded face selectors, fdm_orientation_deg, max_deflection_mm, and materials with filament, powder and resin"});
            }
            if matches!(
                name.as_str(),
                "assembly_optimize_process_mix" | "assembly_evaluate_dfm_delta"
            ) {
                let fields = &mut tool["inputSchema"]["properties"];
                fields["mechanical_by_part"] = json!({"type":"object","description":"Load cases and grades for every manufactured member"});
                fields["load_kg"] =
                    json!({"type":"number","minimum":0.01,"maximum":20,"default":1});
                fields["min_safety_factor"] =
                    json!({"type":"number","minimum":1,"maximum":10,"default":1.8});
                fields["batch_qty"]["maximum"] = json!(1_000_000);
                if name == "assembly_evaluate_dfm_delta" {
                    fields["geometry_changes"] = json!({"type":"object","description":"Proposed replayable geometry edits by part ID. Only a matching issued STEP counts as applied."});
                }
            }
            if Self::studio_analysis(&name) {
                let fields = &mut tool["inputSchema"]["properties"];
                if matches!(
                    name.as_str(),
                    "fea_analyze_load"
                        | "octos_optimize_design"
                        | "mdo_recommend_process_mix"
                        | "assembly_simulate_contact_fit"
                        | "assembly_verify_deformed_fit"
                        | "assembly_monte_carlo_yield"
                ) {
                    fields["mechanical_by_part"] = json!({"type":"object","description":"Static cases and material grades indexed by manufactured part ID"});
                }
                if matches!(
                    name.as_str(),
                    "assembly_verify_deformed_fit"
                        | "assembly_monte_carlo_yield"
                        | "assembly_simulate_contact_fit"
                ) {
                    fields["cooling_layout"] = json!({"type":"string","enum":["conformal","straight"],"default":"conformal"});
                    if name == "assembly_verify_deformed_fit" {
                        fields["trials"] = json!({"type":"integer","minimum":100,"maximum":10000,
                            "description":"Also sample this exact measured assembly. Results are in sampling."});
                        fields["seed"] = json!({"type":"integer","minimum":0});
                    }
                }
                if name == "datum_lock_and_offset" {
                    fields["studio_finished"] = json!({"type":"boolean","description":"Inspect a replayed, already compensated revision"});
                }
                if matches!(
                    name.as_str(),
                    "octos_optimize_design" | "mdo_recommend_process_mix"
                ) {
                    fields["process_pool"] = json!({"type":"array","minItems":1,"uniqueItems":true,
                        "items":{"enum":["fdm","sls_mjf","sla","mold","cnc"]}});
                }
                if name == "octos_optimize_design" {
                    fields["scale_batch"] = json!({"type":"integer","minimum":1});
                }
                fields["studio_processes"] = json!({"type":"object"});
                fields["studio_mesh_overrides"] = json!({"type":"object"});
                fields["geometry_changes"] = json!({"type":"object"});
                fields["studio_quotes"] = json!({"type":"object"});
                fields["studio_units"] = json!({"type":"array"});
                fields["studio_revision"] = json!({"type":"string"});
                fields["studio_source_sha256"] = json!({"type":"string"});
                fields["batch_qty"] = json!({"type":"integer","minimum":1});
            }
            for k in ["batch_qty", "batch_volume", "initial_batch", "scale_batch"] {
                if let Some(field) = tool["inputSchema"]["properties"].get_mut(k) {
                    field["maximum"] = json!(1_000_000);
                }
            }
        }
        tools
    }
}
