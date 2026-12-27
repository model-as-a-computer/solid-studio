use super::*;

#[derive(Deserialize)]
struct ZonesUpdate<'a> {
    zone_kind: &'a str,
    part_ids: Option<Vec<String>>,
    anchor: &'a str,
    rule_text: Option<&'a str>,
}
#[derive(Deserialize)]
struct ProposalReview<'a> {
    proposal_id: Option<&'a str>,
    action: &'a str,
}
#[derive(Deserialize)]
struct DfmApplyDecision<'a> {
    finding_id: &'a str,
    option_id: &'a str,
}
#[derive(Deserialize)]
struct BomSwitchProcess<'a> {
    #[serde(alias = "group_id")]
    part_group_id: &'a str,
    process: &'a str,
    batch_volume: Option<u32>,
}
#[derive(Deserialize)]
struct DeliverExportPack<'a> {
    output_dir: &'a str,
    sync_urdf_path: Option<&'a str>,
}

impl McpServer {
    pub(super) fn brief_ingest(&mut self, args: &Value) -> Result<Value, ToolError> {
        if let Some(value) = args.get("reference_paths") {
            if args.get("adora_dir").is_some() || args.get("so102_dir").is_some() {
                return Err("Choose reference_paths or a legacy template, not both".into());
            }
            let inputs = value
                .as_array()
                .filter(|a| !a.is_empty())
                .ok_or("Provide at least one reference file")?;
            let mut references = Vec::with_capacity(inputs.len());
            for item in inputs {
                let path = item
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or("Missing file path")?;
                references.push(solid_ingest::references::Reference::collect(Path::new(
                    path,
                ))?);
            }
            solid_ingest::references::validate_set(&references)?;
            return Ok(
                json!({"stage":"brief","inspection_only":true,"references":references,
                "intent_text":args["intent_text"].as_str().unwrap_or(""),"applied":false}),
            );
        }
        let adora_dir = args.get("adora_dir").and_then(|v| v.as_str());
        let so102_dir = args.get("so102_dir").and_then(|v| v.as_str());
        let intent_text = args.get("intent_text").and_then(|v| v.as_str());
        let brief = self
            .session
            .run_brief_ingest(adora_dir, so102_dir, intent_text)?;
        Ok(json!({
            "stage": "brief",
            "brief": brief,
            "gates": self.session.model.reference_checks(),
        }))
    }

    pub(super) fn zones_update(&mut self, args: &Value) -> Result<Value, ToolError> {
        let ZonesUpdate {
            zone_kind: kind_str,
            part_ids,
            anchor,
            rule_text,
        } = input(args)?;
        let part_ids = part_ids.unwrap_or_default();
        let anchor = anchor.trim();
        let rule_text = rule_text.unwrap_or("");
        let rule_text = rule_text.to_owned();
        let kind = match kind_str.to_ascii_lowercase().as_str() {
            "preserve" => ZoneKind::Preserve,
            "avoid" => ZoneKind::Avoid,
            "grow" => ZoneKind::Grow,
            _ => return Err(format!("Invalid zone_kind '{}'", kind_str).into()),
        };
        let zones = self
            .session
            .update_zone(kind, part_ids, anchor.to_owned(), rule_text)?;
        let locked = zones.iter().any(|z| z.anchor == anchor && z.locked);
        let mut reply = json!({
            "viewport_mode": "zones",
            "zones": zones,
            "anchor": anchor,
            "locked": locked,
        });
        if self.session.require_reference().is_ok() {
            reply["preserved_mount_locked"] = json!(zones
                .iter()
                .any(|z| z.anchor == "@left_shoulder_mount" && z.locked));
        }
        Ok(reply)
    }

    pub(super) fn explore_pareto(&mut self, args: &Value) -> Result<Value, ToolError> {
        // P1-17: Exploration is non-mutating — never overwrite session.model.batch_volume!
        let mut eval_model = self.session.model.clone();
        if let Some(n) = args.get("batch_volume").and_then(|v| v.as_u64()) {
            eval_model
                .set_batch_volume(n as u32)
                .map_err(|e| e.to_string())?;
        }
        let payload_g = args
            .get("payload_g")
            .and_then(|v| v.as_f64())
            .unwrap_or(eval_model.constraints.min_payload_g);
        let max_def = args
            .get("max_deflection_mm")
            .and_then(|v| v.as_f64())
            .unwrap_or(eval_model.constraints.max_deflection_mm);
        let baseline = solid_physics::adora_reference::solve_variant_physics(
            "orig_10_31",
            payload_g,
            &eval_model.constraints,
        );
        let candidates = eval_model.explore_pareto(payload_g, max_def);
        let rec_plan_id = candidates
            .iter()
            .find(|c| c.recommended)
            .map(|c| c.id.clone());
        Ok(json!({
            "stage": "explore",
            "batch_volume": eval_model.batch_volume,
            "inflection_volume": INFLECTION_VOLUME,
            "baseline_10_31": baseline,
            "candidates": candidates,
            "recommended_plan_id": rec_plan_id,
        }))
    }

    pub(super) fn proposal_review(&mut self, args: &Value) -> Result<Value, ToolError> {
        let ProposalReview {
            proposal_id: pid,
            action,
        } = input(args)?;
        let pid = pid.unwrap_or("");

        let snap = self.session.review_proposal(pid, action)?;
        Ok(json!({
            "proposal": snap,
            "gates": self.session.model.reference_checks(),
        }))
    }

    pub(super) fn dfm_inspect(&mut self, args: &Value) -> Result<Value, ToolError> {
        let plan_id = args
            .get("plan_id")
            .and_then(|v| v.as_str())
            .unwrap_or("plan_b");
        if let Some(n) = args.get("batch_volume").and_then(|v| v.as_u64()) {
            self.session
                .model
                .set_batch_volume(n as u32)
                .map_err(|e| e.to_string())?;
        }
        self.session.active_stage = Stage::Tune;
        self.session.viewport_mode = ViewportMode::Dfm;
        let report = self.session.model.dfm_inspect(plan_id);
        Ok(json!({
            "dfm": report,
            "gates": self.session.model.reference_checks(),
        }))
    }

    pub(super) fn dfm_apply_decision(&mut self, args: &Value) -> Result<Value, ToolError> {
        let DfmApplyDecision {
            finding_id,
            option_id,
        } = input(args)?;

        let report = self.session.dfm_apply_decision(finding_id, option_id)?;
        let bom = self.session.model.compute_bom_ledger();
        let gates = self.session.model.reference_checks();
        Ok(json!({
            "dfm": report,
            "bom_unit_tco_cny": bom.unit_tco_cny,
            "upfront_mold_cny": bom.upfront_mold_cny,
            "gates": gates,
        }))
    }

    pub(super) fn bom_switch_process(&mut self, args: &Value) -> Result<Value, ToolError> {
        let BomSwitchProcess {
            part_group_id: group_id,
            process,
            batch_volume: batch,
        } = input(args)?;

        let bom = self
            .session
            .switch_bom_process_str(group_id, process, batch)?;
        let gates = self.session.model.reference_checks();
        Ok(json!({
            "bom": bom,
            "gates": gates,
        }))
    }

    pub(super) fn deliver_export_pack(&mut self, args: &Value) -> Result<Value, ToolError> {
        let DeliverExportPack {
            output_dir,
            sync_urdf_path: sync_urdf,
        } = input(args)?;

        let manifest = self.session.deliver(output_dir, sync_urdf)?;
        Ok(json!({
            "manifest": manifest,
        }))
    }

    pub(super) fn zoom_navigate(&mut self, args: &Value) -> Result<Value, ToolError> {
        let level_str = args
            .get("level")
            .and_then(|v| v.as_str())
            .ok_or("Missing required field 'level'")?;
        let level = ZoomLevel::from_str_loose(level_str)
            .ok_or_else(|| format!("Invalid zoom level '{}'", level_str))?;
        let target_id = args.get("target_id").and_then(|v| v.as_str());
        let fullscreen = args
            .get("fullscreen")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let variant_id = args.get("variant_id").and_then(|v| v.as_str());
        let scope = self
            .session
            .zoom_navigate(level, target_id, fullscreen, variant_id)?;
        Ok(json!({
            "zoom": scope,
        }))
    }

    pub(super) fn occt_apply_dfm_edit(&mut self, args: &Value) -> Result<Value, ToolError> {
        let step_path = args
            .get("step_path")
            .and_then(|v| v.as_str())
            .ok_or("Missing required field 'step_path'")?;
        let param = |v: &Value, k: &str| {
            v.get(k)
                .map(|x| {
                    x.as_str()
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_owned)
                        .ok_or_else(|| format!("Expected a non-empty {k}"))
                })
                .transpose()
        };
        let selected = solid_occt::dfm_input(
            Path::new(step_path),
            param(args, "part_id")?.as_deref(),
            param(args, "input_sha256")?.as_deref(),
            self.session.assembly.as_ref(),
        )
        .map_err(|e| e.to_string())?;
        let out_path = param(args, "output_step_path")?.unwrap_or_else(|| {
            let n = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            solid_domain::resolve_solidworks_home()
                .join("out/dfm_exports")
                .join(format!("occt-edited-{}-{n}.step", std::process::id()))
                .display()
                .to_string()
        });
        let op = param(args, "op")?.unwrap_or_else(|| "all".into());
        if !matches!(
            op.as_str(),
            "all" | "draft" | "fillet" | "coring" | "shrinkage"
        ) {
            return Err(format!("Unknown DFM operation {op}").into());
        }
        let p = args.get("params").unwrap_or(args);
        if !p.is_object() {
            return Err("Expected a params object".into());
        }
        let amount = |name: &str, k: &str, default: f64| -> Result<Option<f64>, String> {
            if op != "all" && op != name {
                if p.get(k).is_some() {
                    return Err(format!("{k} is incompatible with operation {op}"));
                }
                return Ok(None);
            }
            let v = p
                .get(k)
                .map(|x| {
                    x.as_f64()
                        .ok_or_else(|| format!("Expected a number for {k}"))
                })
                .transpose()?;
            if name == "coring" && op == "all" && v.is_none() {
                return Ok(None);
            }
            let value = v.unwrap_or(default);
            if op == name && value <= 0. {
                return Err(format!("Expected positive {k}"));
            }
            Ok(Some(value))
        };
        let req = OcctDfmEditRequest {
            input_step: selected.display().to_string(),
            output_step: out_path,
            output_stl: param(p, "output_stl")?,
            draft_deg: amount("draft", "draft_deg", 2.)?,
            fillet_mm: amount("fillet", "fillet_mm", 1.)?,
            coring_mm: amount("coring", "coring_mm", 1.2)?,
            shrinkage_pct: amount("shrinkage", "shrinkage_pct", 0.55)?,
        };
        let res = self.session.run_occt_dfm_edit(&req)?;
        Ok(json!({
            "occt_result": res,
        }))
    }

    pub(super) fn moldflow_run_fast(&mut self, args: &Value) -> Result<Value, ToolError> {
        study::reference_part(args)?;
        let resin_id = study::text(args, "resin_id")?.unwrap_or("pc_abs_pc345k");
        let candidate_id = study::text(args, "candidate_id")?.unwrap_or("G1");
        let runner_kind = study::text(args, "runner_kind")?;
        let apply_decision = study::flag(args, "apply_decision")?;
        let custom_gates: Option<Vec<GatePoint>> = args
            .get("gates")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .map_err(|e| format!("Invalid reference gates: {e}"))?;
        if runner_kind.is_some() && custom_gates.is_none() {
            return Err("A custom runner requires gate coordinates".into());
        }
        let result = self.session.run_moldflow_fast(
            resin_id,
            candidate_id,
            custom_gates,
            runner_kind,
            apply_decision,
        )?;
        let bom = self.session.model.compute_bom_ledger();
        Ok(json!({
            "moldflow": result,
            "bom_unit_tco_cny": bom.unit_tco_cny,
            "gates": self.session.model.reference_checks(),
        }))
    }

    pub(super) fn moldflow_verify_3d_batch(&mut self, args: &Value) -> Result<Value, ToolError> {
        // Reading a supplied recording is independent of the active design.
        if args.get("recording_path").is_none() {
            self.session.require_reference()?;
        }
        Ok(study::batch(args)?)
    }
}
