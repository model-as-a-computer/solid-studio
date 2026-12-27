use crate::EngineSession;
use solid_deliver::adora_reference::export_delivery_pack;
use solid_dfm_tco::ledger;
use solid_domain::{
    DesignBrief, ManufacturingProcess, ProposalSnapshot, ProposalStatus, SpatialZone, Stage,
    ViewportMode, ZoneKind,
};
use solid_ingest::ingest_workspace;
use std::path::PathBuf;

impl EngineSession {
    pub fn run_brief_ingest(
        &mut self,
        adora_dir: Option<&str>,
        so102_dir: Option<&str>,
        intent_text: Option<&str>,
    ) -> Result<DesignBrief, String> {
        self.require_reference()?;
        let adora = adora_dir
            .map(PathBuf::from)
            .unwrap_or_else(|| self.adora_dir.clone());
        let reference = so102_dir
            .map(PathBuf::from)
            .unwrap_or_else(|| self.so102_dir.clone());
        if adora_dir.is_some() || so102_dir.is_some() || (adora.exists() && reference.exists()) {
            // Stage both inputs. A bad second path must not install half a
            // template or mix the previous ingest report with a new brief.
            let report = ingest_workspace(&adora, &reference).map_err(|e| e.to_string())?;
            self.adora_dir = adora;
            self.so102_dir = reference;
            self.brief.constraints.arm_length_locked_mm = report.urdf.arm_reach_mm;
            self.brief.constraints.base_spacing_locked_mm = report.urdf.dual_arm_spacing_mm;
            self.model.constraints = self.brief.constraints.clone();
            self.brief.ingest_report = Some(report);
        }
        if let Some(t) = intent_text.map(str::trim).filter(|t| !t.is_empty()) {
            self.brief.intent_text = t.to_owned();
        }
        self.active_stage = Stage::Brief;
        self.sync_active_project_dirty("更新 Brief 工程输入与约束基线", true);
        Ok(self.brief.clone())
    }

    pub fn update_zone(
        &mut self,
        zone_kind: ZoneKind,
        part_ids: Vec<String>,
        anchor: String,
        rule_text: String,
    ) -> Result<Vec<SpatialZone>, String> {
        let locked = matches!(zone_kind, ZoneKind::Preserve | ZoneKind::Avoid);
        let anchor = anchor.trim();
        if anchor.is_empty()
            || part_ids
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                != part_ids.len()
        {
            return Err("Specify a nonempty anchor and distinct part IDs".into());
        }
        let existing = self.zones.iter().find(|z| z.anchor == anchor);
        let world_pos_mm = if let Some(asm) = &self.assembly {
            // An edit without new members keeps the original selection and its centre.
            let ids = if part_ids.is_empty() {
                existing.map_or(&[][..], |z| z.part_ids.as_slice())
            } else {
                &part_ids
            };
            let mut center = [0.; 3];
            if ids.is_empty() {
                for (i, v) in center.iter_mut().enumerate() {
                    *v = 0.5 * (asm.bbox_min_mm[i] as f64 + asm.bbox_max_mm[i] as f64);
                }
            } else {
                for id in ids {
                    let part = asm.parts.iter().find(|p| &p.part_id == id).ok_or_else(|| {
                        format!(
                            "E_PART_NOT_FOUND: Part '{id}' not found in active assembly '{}'",
                            asm.assembly_name
                        )
                    })?;
                    for (i, v) in center.iter_mut().enumerate() {
                        *v += 0.5
                            * (part.metrics.bbox_min_mm[i] as f64
                                + part.metrics.bbox_max_mm[i] as f64)
                            / ids.len() as f64;
                    }
                }
            }
            center.map(|v| (v * 100.).round() / 100.)
        } else {
            // Only explicit examples have known anchors before loading CAD.
            self.require_reference()
                .map_err(|_| "Load CAD with cad_load_assembly before placing a zone")?;
            existing
                .ok_or("Unknown example anchor. Load CAD to define new anchors.")?
                .world_pos_mm
        };

        if let Some(existing) = self.zones.iter_mut().find(|z| z.anchor == anchor) {
            existing.kind = zone_kind;
            if !part_ids.is_empty() {
                existing.part_ids = part_ids;
            }
            if !rule_text.is_empty() {
                existing.rule_text = rule_text;
            }
            existing.world_pos_mm = world_pos_mm;
            existing.locked = locked;
        } else {
            self.zones.push(SpatialZone {
                id: format!("zone_custom_{}", self.zones.len() + 1),
                kind: zone_kind,
                label: anchor.to_owned(),
                anchor: anchor.to_owned(),
                part_ids,
                locked,
                rule_text,
                world_pos_mm,
            });
        }
        self.viewport_mode = ViewportMode::Zones;
        self.sync_active_project_dirty(&format!("更新空间约束区 {anchor}"), true);
        Ok(self.zones.clone())
    }

    pub fn review_proposal(
        &mut self,
        proposal_id: &str,
        action: &str,
    ) -> Result<ProposalSnapshot, String> {
        self.require_reference()?;
        let req_id = proposal_id.trim();
        // P1-17: Never fabricate or silently accept an unknown/absent proposal ID!
        if self.proposal.proposal_id.is_empty() {
            return Err(format!(
                "E_PROPOSAL_NOT_FOUND: No active proposal exists in the current session (requested '{}')",
                req_id
            ));
        }
        if !req_id.is_empty() && req_id != self.proposal.proposal_id {
            return Err(format!(
                "E_PROPOSAL_NOT_FOUND: Proposal '{}' does not match active proposal '{}'",
                req_id, self.proposal.proposal_id
            ));
        }
        match action.trim().to_ascii_lowercase().as_str() {
            "preview_ghost" | "ghost" => {
                self.proposal.status = ProposalStatus::GhostPreview;
                self.proposal.ghost_enabled = true;
                self.proposal.temp_tab_active = true;
            }
            "accept" => {
                // P1-17: Make `accept` idempotent so repeated accepts do not keep incrementing version!
                if self.proposal.status != ProposalStatus::Accepted {
                    self.proposal.status = ProposalStatus::Accepted;
                    self.proposal.version += 1;
                    self.proposal.temp_tab_active = false;
                    self.selected_plan_id = "plan_b".to_string();
                    self.active_stage = Stage::Tune;
                    self.sync_active_project_dirty(
                        &format!("采纳结构增强提案 {}", self.proposal.proposal_id),
                        true,
                    );
                }
            }
            "decline" | "reject" => {
                self.proposal.status = ProposalStatus::Declined;
                self.proposal.ghost_enabled = false;
                self.proposal.temp_tab_active = false;
            }
            other => {
                return Err(format!(
                    "Unsupported proposal_review action '{}'; expected preview_ghost | accept | decline",
                    other
                ));
            }
        }
        Ok(self.proposal.clone())
    }

    pub fn dfm_apply_decision(
        &mut self,
        finding_id: &str,
        option_id: &str,
    ) -> Result<solid_domain::DfmInspectionReport, String> {
        self.require_reference()?;
        let rep = self
            .model
            .dfm_apply_decision(finding_id, option_id)
            .map_err(|e| e.to_string())?;
        self.active_stage = Stage::Tune;
        self.sync_active_project_dirty(&format!("DFM 拍板 {} -> {}", finding_id, option_id), true);
        Ok(rep)
    }

    pub fn deliver(
        &mut self,
        output_dir: &str,
        sync_urdf_path: Option<&str>,
    ) -> Result<solid_domain::DeliveryManifest, String> {
        self.require_reference()?;
        let out = PathBuf::from(output_dir);
        let src_urdf = self.adora_dir.join("adora_nano/adora_nano.urdf");
        let src_ref = if src_urdf.exists() {
            Some(src_urdf.as_path())
        } else {
            None
        };
        let sync_pb = sync_urdf_path.map(PathBuf::from);
        let manifest = export_delivery_pack(&out, src_ref, &self.model, sync_pb.as_deref())
            .map_err(|e| e.to_string())?;
        self.active_stage = Stage::Ship;
        self.last_delivery = Some(manifest.clone());
        if self.projects.is_open() {
            let st = self.snapshot_state();
            if !manifest.reference_only
                && manifest.all_gates_passed
                && solid_domain::passed_all_gates(&manifest.gates)
            {
                self.projects.mark_delivery_fresh(st);
            } else {
                self.projects
                    .mark_state_mutated("Delivery gates incomplete", true, st);
            }
        }
        Ok(manifest)
    }

    pub fn switch_bom_process_str(
        &mut self,
        group_id: &str,
        process_str: &str,
        batch_volume: Option<u32>,
    ) -> Result<solid_domain::BomLedger, String> {
        self.require_reference()?;
        if let Some(n) = batch_volume {
            self.model.set_batch_volume(n).map_err(|e| e.to_string())?;
        }
        let proc = ManufacturingProcess::from_str_loose(process_str)
            .ok_or_else(|| format!("Unknown manufacturing process '{}'", process_str))?;
        let ledger = self
            .model
            .bom_switch_process(group_id, proc)
            .map_err(|e| e.to_string())?;
        self.sync_active_project_dirty(
            &format!(
                "切换 BOM 工艺 {} -> {} (N={} 台, TCO ¥{:.0})",
                group_id,
                proc.display_zh(),
                ledger.batch_volume,
                ledger.unit_tco_cny
            ),
            true,
        );
        Ok(ledger)
    }
}
