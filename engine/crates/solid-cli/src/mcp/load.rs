//! The single-mesh checks accept either the historical endpoint controls or
//! the same explicit load case that Studio uses for sizing and issuing.
use crate::EngineSession;
use serde_json::{json, Value};
use solid_moldflow::{
    mechanics::Case,
    structural_fea::{analyze_load_case, compare_material_cases, FeaLoadRequest},
};
use std::path::Path;

pub(super) fn schema(properties: &mut Value, compare: bool) {
    let face = json!({"oneOf":[
        {"type":"object","required":["kind"],"properties":{"kind":{"const":"auto"}},"additionalProperties":false},
        {"type":"object","required":["kind","side"],"properties":{"kind":{"const":"end"},
          "side":{"enum":["min_x","max_x","min_y","max_y","min_z","max_z"]}},"additionalProperties":false},
        {"type":"object","required":["kind","face","point_mm"],"properties":{"kind":{"const":"pick"},
          "face":{"type":"integer","minimum":0},"point_mm":{"type":"array","items":{"type":"number"},
          "minItems":3,"maxItems":3}},"additionalProperties":false}
    ]});
    properties["load_case"] = json!({
        "type":"object","additionalProperties":false,
        "description":"Single mesh. Use in place of load_axis and fixed_end. Face indices are zero-based. Equivalent static forces only. Drop uses the picked or corner grid patch, clamp the picked or central patch, and pressure the full selected end. Apply clamp and drop inward and pressure outward along the face normal. Torque takes a force-couple magnitude in N and reports the resulting moment in N mm.",
        "required":["scenario","fixed","loaded","force_axis","fdm_orientation_deg","max_deflection_mm"],
        "properties":{
            "fixed":face,"loaded":face,
            "scenario":{"enum":["cantilever_load","drop_enclosure","fastener_clamp","torque","internal_pressure","custom"]},
            "force_axis":{"enum":["-z","+z","-y","+y","-x","+x"]},
            "fdm_orientation_deg":{"enum":[0,90]},
            "max_deflection_mm":{"type":"number","minimum":0.05,"maximum":25}
        }
    });
    properties["load_n"] = json!({"type":"number","minimum":0.05,"maximum":50000,"default":9.81});
    properties[if compare { "min_fos_req" } else { "target_fos" }] =
        json!({"type":"number","minimum":1,"maximum":10,"default":2});
    if compare {
        properties["materials"] = json!({"type":"array","minItems":1,"maxItems":50,"uniqueItems":true,
            "items":{"type":"string","minLength":1}});
    }
}

pub(super) fn analysis(session: &EngineSession, args: &Value, compare: bool) -> Result<Value, String> {
    let input = args.as_object().ok_or("Expected load inputs")?;
    for (key, v) in input {
        let valid = match key.as_str() {
            "mesh_path" | "part_id" | "load_axis" | "fixed_end" => {
                v.as_str().is_some_and(|s| !s.trim().is_empty())
            }
            "load_case" => v.is_object(),
            "load_n" => v.is_number(),
            "target_fos" if !compare => v.is_number(),
            "out_dir" | "material_id" if !compare => v.as_str().is_some_and(|s| !s.trim().is_empty()),
            "export_calculix_inp" if !compare => v.is_boolean(),
            "min_fos_req" if compare => v.is_number(),
            "batch_qty" if compare => v.as_u64().is_some_and(|n| (1..=1_000_000).contains(&n)),
            "materials" if compare => v.is_array(),
            _ => false,
        };
        if !valid {
            return Err(format!("Unexpected or invalid load input {key}"));
        }
    }
    let case: Option<Case> = args
        .get("load_case")
        .map(|v| serde_json::from_value(v.clone()))
        .transpose()
        .map_err(|e| format!("Invalid load_case: {e}"))?;
    if case.is_some() && (input.contains_key("load_axis") || input.contains_key("fixed_end")) {
        return Err("Choose either load_case or load_axis/fixed_end".into());
    }
    let (mesh, part) = session.resolve_mesh_path_for_tool(
        args["mesh_path"].as_str().map(Path::new),
        args["part_id"].as_str(),
    )?;
    let part = part.as_deref().unwrap_or("part");
    let load_n = args["load_n"].as_f64().unwrap_or(9.81);
    let axis = args["load_axis"].as_str().unwrap_or("-z");
    let fixed = args["fixed_end"].as_str().unwrap_or("auto_root");
    if compare {
        let grades: Option<Vec<String>> = args
            .get("materials")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|e| format!("Invalid materials: {e}"))?;
        let report = compare_material_cases(
            &mesh,
            part,
            grades.as_deref(),
            load_n,
            axis,
            fixed,
            args["batch_qty"].as_u64().unwrap_or(200) as u32,
            args["min_fos_req"].as_f64().unwrap_or(2.),
            case.as_ref(),
        )?;
        serde_json::to_value(report).map_err(|e| e.to_string())
    } else {
        let report = analyze_load_case(
            &FeaLoadRequest {
                mesh_path: &mesh,
                part_id: part,
                load_n,
                load_axis: axis,
                fixed_end: fixed,
                material_id: args["material_id"].as_str(),
                export_calculix_inp: args["export_calculix_inp"].as_bool().unwrap_or(false),
                out_dir: args["out_dir"].as_str().map(Path::new),
            },
            case.as_ref(),
            args["target_fos"].as_f64().unwrap_or(2.),
        )?;
        serde_json::to_value(report).map_err(|e| e.to_string())
    }
}
