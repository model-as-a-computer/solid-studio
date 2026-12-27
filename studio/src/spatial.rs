//! Persistent face annotations and measured geometry edits. The immutable
//! imported graph is the base for every replay, including undo and reopen.
use super::*;
use crate::cad_loader::{
    compute_part_metrics, compute_process_options, digest_bytes, triangles_to_trimesh, TriMesh,
};
use serde_json::{json, Value};
use solid_geometry::{Changes, Point, Region, Triangle, Zone};
use std::collections::BTreeMap;

pub(super) fn triangles(part: &PartNode) -> Result<Vec<Triangle>, String> {
    let mesh = TriMesh::read_meshbin(Path::new(&part.meshbin_path)).ok_or("无法读取标注零件网格")?;
    Ok(mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| t.map(|i| mesh.positions[i as usize]))
        .collect())
}

pub(super) fn changes(pins: &[SpatialCommentPin]) -> BTreeMap<String, Changes> {
    let mut grouped = BTreeMap::<String, Changes>::new();
    for p in pins {
        let Some(zone) = &p.region else {
            continue;
        };
        let c = grouped.entry(p.part_id.clone()).or_default();
        if p.surface_digest.is_none() && zone.kind != Region::Note {
            c.zones.push(zone.clone());
        }
        if let Some(edit) = &p.offset {
            c.offsets.push(edit.clone());
        }
    }
    grouped
}

fn operations(pins: &[SpatialCommentPin], plans: &adaptation::Plans) -> BTreeMap<String, Changes> {
    let mut grouped = changes(pins);
    for (id, p) in plans {
        if let Some(a) = &p.allowance {
            grouped.entry(id.clone()).or_default().allowance = Some(a.clone());
        }
        if !p.walls.is_empty() {
            grouped.entry(id.clone()).or_default().walls = p.walls.clone();
        }
        if let Some(a) = &p.applied {
            grouped.entry(id.clone()).or_default().adaptation = Some(a.clone());
        }
    }
    grouped
}

pub(super) fn rebuild(
    base: &AssemblyGraph,
    g: &mut AssemblyGraph,
    pins: &[SpatialCommentPin],
    batch: u32,
    plans: &adaptation::Plans,
) -> Result<(), String> {
    let grouped = operations(pins, plans);
    let mut next = g.clone();
    for p in &mut next.parts {
        let original = base.part_by_id(&p.part_id).ok_or("找不到原始零件")?;
        p.metrics = original.metrics.clone();
        p.meshbin_path = original.meshbin_path.clone();
        p.options = original.options.clone();
        p.recommended_process = original.recommended_process;
        let Some(recipes) = grouped.get(&p.part_id) else {
            continue;
        };
        let raw = triangles(original)?;
        let mut live = raw.clone();
        let mut past = Changes::default();
        for pin in pins
            .iter()
            .filter(|q| q.part_id == p.part_id && q.surface_digest.is_none())
        {
            let Some(z) = &pin.region else {
                continue;
            };
            if z.from_step != past.offsets.len()
                || z.xyz != pin.world_pos
                || !solid_geometry::contains(&z.face, z.xyz)
                || !pin
                    .face_id
                    .and_then(|id| live.get(id))
                    .is_some_and(|t| *t == z.face)
                || pin.applied != pin.offset.is_some()
                || !(0.01..=10000.).contains(&z.radius_mm)
            {
                return Err("批注与源零件的面或操作顺序不匹配".into());
            }
            if z.kind != Region::Note {
                past.zones.push(z.clone());
            }
            if let Some(r) = &pin.offset {
                if r.pin != pin.pin_num || r.face != z.face || r.at != z.xyz {
                    return Err("偏移与批注不匹配".into());
                }
                past.offsets.push(r.clone());
                live = solid_geometry::replay(raw.clone(), &past)?;
            }
        }
        if !recipes.walls.is_empty() || recipes.adaptation.is_some() || recipes.allowance.is_some() {
            live = solid_geometry::replay(raw.clone(), recipes)?;
        }
        for pin in pins
            .iter()
            .filter(|q| q.part_id == p.part_id && q.surface_digest.is_some())
        {
            let z = pin.region.as_ref().ok_or("缺少已加工面的标注")?;
            if pin.surface_digest.as_ref() != Some(&solid_geometry::dfm::digest(&live))
                || pin.applied
                || pin.offset.is_some()
                || z.xyz != pin.world_pos
                || !solid_geometry::contains(&z.face, z.xyz)
                || pin.face_id.and_then(|i| live.get(i)) != Some(&z.face)
            {
                return Err("当前修改会改变已标注的加工面，请先撤销该标注".into());
            }
        }
        if recipes.allowance.is_some()
            || !recipes.offsets.is_empty()
            || !recipes.walls.is_empty()
            || recipes
                .adaptation
                .as_ref()
                .is_some_and(|a| a.recipe.changes_mesh())
        {
            let key = digest_bytes(
                &serde_json::to_vec(&(original.meshbin_path.as_str(), recipes)).map_err(|e| e.to_string())?,
            );
            let dir = paths::v2_cache_dir().join("edits");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let file = dir.join(format!("{key}.meshbin"));
            let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
            triangles_to_trimesh(&live)
                .write_meshbin(&tmp)
                .map_err(|e| e.to_string())?;
            std::fs::rename(tmp, &file).map_err(|e| e.to_string())?;
            p.meshbin_path = file.to_string_lossy().into_owned();
            let saved = triangles(p)?;
            if saved != live {
                return Err("保存后几何复测失败".into());
            }
            p.metrics = compute_part_metrics(&saved, &p.part_id, Some((base.bbox_min_mm, base.bbox_max_mm)));
            (p.recommended_process, p.options) = compute_process_options(&p.metrics, &p.part_id, batch);
        }
        if let Some(a) = recipes.adaptation.as_ref().filter(|a| a.process == "cnc") {
            let rate = solid_geometry::machining::estimate(
                a.recipe.method,
                p.metrics.bbox_size_mm,
                p.metrics.volume_cm3,
                p.metrics.surface_area_cm2,
                a.cnc_features.as_ref().map_or(0, |f| f.undersize(3.)),
                1.,
            );
            if let Some(q) = p.options.iter_mut().find(|q| q.process == ProcessKind::Cnc) {
                q.unit_cost_cny = rate.single_piece_cny;
                q.rationale = format!(
                    "{} 次装夹 · 估算 {:.1} 分钟/件 · 夹具另核",
                    a.setups, rate.minute_cycle
                );
            }
        }
    }
    for i in 0..3 {
        next.bbox_min_mm[i] = next
            .parts
            .iter()
            .map(|p| p.metrics.bbox_min_mm[i])
            .fold(f32::INFINITY, f32::min);
        next.bbox_max_mm[i] = next
            .parts
            .iter()
            .map(|p| p.metrics.bbox_max_mm[i])
            .fold(f32::NEG_INFINITY, f32::max);
    }
    *g = next;
    Ok(())
}

impl StudioState {
    pub(super) fn geometry_changes(&self) -> Result<Value, String> {
        let mut edited = BTreeMap::new();
        let mut selected = operations(&self.datum_lock.pins, &self.engineering.plans);
        for pin in self
            .datum_lock
            .pins
            .iter()
            .filter(|pin| pin.surface_digest.is_some())
        {
            let Some(z) = pin.region.as_ref().filter(|z| z.kind != Region::Note) else {
                continue;
            };
            selected
                .entry(pin.part_id.clone())
                .or_default()
                .finished_zones
                .push(z.clone());
        }
        for (id, c) in selected {
            edited.insert(
                self.workspace
                    .part_map
                    .get(&id)
                    .ok_or("标注未匹配引擎零件")?
                    .clone(),
                c,
            );
        }
        Ok(json!(edited))
    }
    pub fn select_brush(&mut self, kind: Region) {
        self.datum_lock.brush = kind;
        self.datum_lock.pin_mode_active = true;
        self.push_receipt(format!("{} · 请点击模型表面", kind.label()));
    }
    fn largest_center(&self, id: &str) -> Result<Point, String> {
        let p = self
            .graph
            .as_ref()
            .and_then(|g| g.part_by_id(id))
            .ok_or("请先选择零件")?;
        let raw = triangles(p)?;
        let area = |t: &Triangle| {
            let [a, b, c] = *t;
            (0..3)
                .map(|i| {
                    let j = (i + 1) % 3;
                    ((b[i] - a[i]) * (c[j] - a[j]) - (b[j] - a[j]) * (c[i] - a[i])).powi(2)
                })
                .sum::<f32>()
        };
        let [a, b, c] = raw
            .iter()
            .max_by(|x, y| area(x).total_cmp(&area(y)))
            .ok_or("零件没有可标注的面")?;
        Ok(std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.))
    }
    pub fn pin_largest_face(&mut self, id: &str, note: Option<&str>) {
        match self.largest_center(id) {
            Ok(point) => self.drop_spatial_comment_pin(id, point, note),
            Err(e) => self.push_receipt(e),
        }
    }
    pub(super) fn preserve_shape(&self, note: &str) -> Result<SpatialCommentPin, String> {
        let p = self.active_part().ok_or("请先选择零件")?;
        let diagonal = (0..3)
            .map(|i| (p.metrics.bbox_max_mm[i] - p.metrics.bbox_min_mm[i]).powi(2))
            .sum::<f32>()
            .sqrt();
        if !diagonal.is_finite() || diagonal > 9999. {
            return Err("整件超出区域范围，请逐面冻结".into());
        }
        let point = self.largest_center(&p.part_id)?;
        self.make_pin(&p.part_id, point, Some(note), Region::Preserve, diagonal + 0.1)
    }
    fn make_pin(
        &self,
        id: &str,
        at: Point,
        note: Option<&str>,
        kind: Region,
        radius: f32,
    ) -> Result<SpatialCommentPin, String> {
        let part = self
            .graph
            .as_ref()
            .and_then(|g| g.part_by_id(id))
            .ok_or("请先选择零件")?;
        let raw = triangles(part)?;
        let (face_id, at) = solid_geometry::regions::surface_anchor(&raw, at)
            .ok_or("未命中零件表面，未落针")?;
        let face = &raw[face_id];
        let name = part.display_name.clone();
        let note = note
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or(kind.label())
            .to_owned();
        let num = self.datum_lock.pins.iter().map(|p| p.pin_num).max().unwrap_or(0) + 1;
        let from_step = self
            .datum_lock
            .pins
            .iter()
            .filter(|p| p.part_id == id && p.applied)
            .count();
        let surface_digest = self
            .engineering
            .plans
            .get(id)
            .is_some_and(|p| {
                !p.walls.is_empty()
                    || p.allowance.is_some()
                    || p.applied.as_ref().is_some_and(|m| m.recipe.changes_mesh())
            })
            .then(|| solid_geometry::dfm::digest(&raw));
        let zone = Zone {
            from_step,
            kind,
            xyz: at,
            radius_mm: if kind == Region::Interface { 0.01 } else { radius },
            face: *face,
        };
        Ok(SpatialCommentPin {
            pin_num: num,
            part_id: id.into(),
            part_name: name,
            world_pos: at,
            face_id: Some(face_id),
            region: Some(zone),
            offset: None,
            surface_digest,
            note,
            applied: false,
        })
    }
    pub fn drop_spatial_comment_pin(&mut self, id: &str, at: Point, note: Option<&str>) {
        let kind = self.datum_lock.brush;
        let pin = match self.make_pin(id, at, note, kind, self.spatial_radius_mm) {
            Ok(pin) => pin,
            Err(e) => {
                self.push_receipt(e);
                return;
            }
        };
        self.place_pin(pin);
    }
    pub(super) fn place_pin(&mut self, pin: SpatialCommentPin) {
        let Some(z) = &pin.region else {
            return;
        };
        let at = pin.world_pos;
        let msg = format!(
            "#{} {} · {} F{} · ({:.3}, {:.3}, {:.3}) mm",
            pin.pin_num,
            z.kind.label(),
            pin.part_name,
            pin.face_id.unwrap_or_default(),
            at[0],
            at[1],
            at[2]
        );
        self.push_undo_snapshot();
        self.selected_part_id = pin.part_id.clone();
        self.datum_lock.pins.push(pin);
        self.refresh_tco();
        self.request_datums();
        self.push_receipt(msg.clone());
        self.push_chat(false, msg);
    }
    pub fn apply_pin_offset(&mut self, delta: &str) -> Result<String, String> {
        let mut pins = self.datum_lock.pins.clone();
        let last = pins.last().ok_or("请先在需修改的端面落针")?;
        if last.part_id != self.selected_part_id {
            return Err("请先在当前所选零件上落针".into());
        }
        if last.surface_digest.is_some() {
            return Err("当前加工面已标注，端面偏移应在工艺改模前应用".into());
        }
        if last.applied {
            return Err("此处偏移已应用，请先撤销或重新落针".into());
        }
        let id = last.part_id.clone();
        let z = last.region.as_ref().ok_or("旧批注缺少面标识，请重新落针")?;
        let value = delta
            .trim()
            .trim_end_matches("mm")
            .trim()
            .parse::<f32>()
            .map_err(|_| "请填写端面偏移量，单位 mm")?;
        let mut graph = self.graph.clone().ok_or("未载入零件")?;
        let p = graph.part_by_id_mut(&id).ok_or("零件不存在")?;
        let zones = changes(&pins).remove(&id).unwrap_or_default().zones;
        let (_, r) = solid_geometry::offset(&triangles(p)?, z.face, z.xyz, last.pin_num, value, &zones)?;
        let msg = format!(
            "#{} · {} 偏移 {:+.3} mm · 复测 {:.3} → {:.3} mm",
            r.pin,
            ["X", "Y", "Z"][r.axis],
            value,
            r.before_mm,
            r.after_mm
        );
        let end = pins.last_mut().unwrap();
        end.offset = Some(r);
        end.applied = true;
        p.decision_state = DecisionState::Pending;
        p.refresh_colors();
        let base = self.workspace.base.as_ref().ok_or("找不到源网格")?;
        rebuild(base, &mut graph, &pins, self.batch_qty, &self.engineering.plans)?;
        self.push_undo_snapshot();
        self.datum_lock.pins = pins;
        self.graph = Some(graph);
        self.invalidate_shape_inputs(&id);
        self.refresh_tco();
        self.refresh_edited_slice();
        self.request_datums();
        Ok(msg)
    }
}

impl StudioState {
    pub(super) fn invalidate_shape_inputs(&mut self, id: &str) {
        self.engineering.layouts.remove(id);
        self.engineering.recipes.remove(id);
        if let Some(p) = self.graph.as_mut().and_then(|g| g.part_by_id_mut(id)) {
            p.fill_quote = None;
        }
        self.filling = Default::default();
        self.last_dfm_export_path = None;
    }
    pub fn allowance_status(&self) -> Option<&solid_geometry::allowance::Plan> {
        self.engineering
            .plans
            .get(&self.selected_part_id)?
            .allowance
            .as_ref()
    }
    pub fn allowance_rules(&self) -> Vec<solid_geometry::allowance::Rule> {
        if let Some(plan) = self.allowance_status() {
            return plan.rules.clone();
        }
        let Some(r) = self.current_report("datum_lock_and_offset") else {
            return vec![];
        };
        let Some(id) = self.workspace.part_map.get(&self.selected_part_id) else {
            return vec![];
        };
        serde_json::from_value(r["proposed_corrections"][id].clone()).unwrap_or_default()
    }
    pub fn toggle_allowance(&mut self) -> Result<String, String> {
        if self.adapting() {
            return Err("等待当前改模完成".into());
        }
        let id = self.selected_part_id.clone();
        let mut next = self.graph.clone().ok_or("请先加载模型")?;
        let p = next.part_by_id_mut(&id).ok_or("请选择自制件")?;
        if p.metrics.is_tiny_hardware {
            return Err("外购件不可修改".into());
        }
        let mut plans = self.engineering.plans.clone();
        let plan = plans.entry(id.clone()).or_default();
        let (summary, expected) = if let Some(applied) = plan.allowance.take() {
            (
                format!("移除 {} 处公差补偿", applied.rules.len()),
                applied.input_sha256,
            )
        } else {
            let rules = self.allowance_rules();
            if rules.is_empty() {
                self.request_datums();
                return Err("当前无可应用补偿，正在核对特征".into());
            }
            let zones = changes(&self.datum_lock.pins)
                .remove(&id)
                .unwrap_or_default()
                .zones;
            let (_, result) = solid_geometry::allowance::prepare(
                &triangles(p)?,
                p.assigned_process.wire_key(),
                &rules,
                &zones,
            )?;
            let digest = result.output_sha256.clone();
            plan.allowance = Some(result);
            (
                format!("{} 处补偿已复测 · 工艺待确认 · 可撤销", rules.len()),
                digest,
            )
        };
        p.decision_state = DecisionState::Pending;
        let base = self.workspace.base.as_ref().ok_or("未找到原始几何")?;
        rebuild(base, &mut next, &self.datum_lock.pins, self.batch_qty, &plans)?;
        let edited = next.part_by_id(&id).ok_or("未找到补偿零件")?;
        if !edited.metrics.is_watertight
            || edited.metrics.is_tiny_hardware
            || solid_geometry::dfm::digest(&triangles(edited)?) != expected
        {
            return Err("补偿后复测不符".into());
        }
        self.push_undo_snapshot();
        self.engineering.plans = plans;
        self.graph = Some(next);
        self.invalidate_shape_inputs(&id);
        self.refresh_tco();
        self.refresh_edited_slice();
        self.request_datums();
        Ok(summary)
    }
}
