//! Display mesh, manufacturing units and cost rollups.
use super::*;

// =========================================================================
// Core AssemblyGraph & Part Geometry Models (V2_WIRE_CONTRACT.md)
// =========================================================================

#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct PartGeometryMetrics {
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
    pub bbox_size_mm: [f32; 3],
    pub centroid_mm: [f32; 3],
    pub volume_cm3: f64,
    pub surface_area_cm2: f64,
    pub tri_count: usize,
    pub overhang_ratio: f32,
    pub is_thin_shell: bool,
    pub is_watertight: bool,
    /// Edges without exactly two opposite uses. Older project snapshots
    /// recorded only the verdict, so a missing count is not a clean mesh.
    pub boundary_edges: Option<usize>,
    /// Computed with the mesh at import/rebuild, never during a UI frame.
    /// Older graphs may not have individual orientation measurements.
    pub sla_fits: Option<[bool; 3]>,
    pub is_outer_cover: bool,
    pub is_tiny_hardware: bool,
}

impl PartGeometryMetrics {
    pub fn printable_solid(&self) -> bool {
        self.is_watertight && self.volume_cm3.is_finite() && self.volume_cm3 > 0.
    }
}

#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct ProcessOptionQuote {
    pub process: ProcessKind,
    pub label: String,
    pub recommended: bool,
    pub unit_cost_cny: f64,
    pub tooling_cost_cny: f64,
    pub lead_time_label: String,
    pub print_time_min: Option<f64>,
    pub mass_g: f64,
    pub rationale: String,
}

#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct PartNode {
    pub part_id: String,
    pub display_name: String,
    pub parent_id: Option<String>,
    pub source_mesh_path: String,
    pub meshbin_path: String,
    pub fill_quote: Option<[f64; 2]>,
    pub mold_capacity: u32,
    /// Piece and tooling charges used by the current batch ledger.
    /// Recomputed from the raw options after every assignment or batch edit.
    pub current_price: Option<[f64; 2]>,
    pub unit_id: String,
    pub metrics: PartGeometryMetrics,
    pub peel_vector_mm: [f32; 3],
    pub peeled: bool,
    pub recommended_process: ProcessKind,
    pub assigned_process: ProcessKind,
    pub decision_state: DecisionState,
    pub options: Vec<ProcessOptionQuote>,
    pub rgba_process: [f32; 4],
    pub rgba_progress: [f32; 4],
    pub rgba_material: [f32; 4],
}

impl PartNode {
    /// Size is a procurement suggestion only. Manufacturing studies,
    /// assignment constraints and release all follow the selected role.
    pub fn is_purchased(&self) -> bool {
        self.assigned_process == ProcessKind::StandardHardware
    }

    // Update advice without replacing a reviewed quote, pin or chosen route.
    pub(crate) fn refresh_recommendation(&mut self, batch: u32) {
        let mut basis = self.metrics.clone();
        basis.is_tiny_hardware = self.is_purchased();
        let (recommended, _) =
            crate::cad_loader::compute_process_options(&basis, &self.part_id, batch);
        self.recommended_process = recommended;
        for q in &mut self.options {
            q.recommended = q.process == recommended;
        }
    }

    pub fn active_quote(&self) -> Option<&ProcessOptionQuote> {
        self.options
            .iter()
            .find(|o| o.process == self.assigned_process)
    }

    pub fn quote_for(&self, proc: ProcessKind) -> Option<&ProcessOptionQuote> {
        self.options.iter().find(|o| o.process == proc)
    }

    pub fn active_unit_cost(&self) -> f64 {
        if !self.metrics.printable_solid() { return 0.; }
        self.current_price.map_or_else(
            || self.active_quote().map_or(0.0, |q| q.unit_cost_cny),
            |v| v[0],
        )
    }

    pub fn active_tooling_cost(&self) -> f64 {
        if !self.metrics.printable_solid() { return 0.; }
        self.current_price.map_or_else(
            || self.active_quote().map_or(0.0, |q| q.tooling_cost_cny),
            |v| v[1],
        )
    }

    pub fn refresh_colors(&mut self) {
        self.rgba_process = self.assigned_process.rgba();
        self.rgba_progress = self.decision_state.rgba();
    }
}

#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct ManufacturingUnit {
    pub unit_id: String,
    pub display_name: String,
    pub locked_indivisible: bool,
    pub process: ProcessKind,
    pub part_ids: Vec<String>,
    pub committed_count: usize,
    pub total_count: usize,
    pub unit_cost_cny: f64,
    pub tooling_cost_cny: f64,
    pub deliverable_label: String,
    pub deliverable_ready: bool,
}

#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct AssemblyRollup {
    pub total_parts: usize,
    pub committed_parts: usize,
    pub exploring_parts: usize,
    pub pending_parts: usize,
    pub progress_pct: u8,
    pub unit_count: usize,
    pub locked_atomic_count: usize,
    pub remaining_by_process: HashMap<String, usize>,
    pub total_unit_cost_cny: f64,
    pub total_tooling_cny: f64,
}

#[derive(Clone, Debug, Default, PartialEq, SerJson, DeJson)]
pub struct AssemblyGraph {
    pub schema_version: String,
    pub source_path: String,
    /// Identity of the bytes used to construct this graph, including linked assets.
    pub loaded_source_sha256: String,
    pub source_format: String,
    pub assembly_name: String,
    pub batch_qty: u32,
    pub bbox_min_mm: [f32; 3],
    pub bbox_max_mm: [f32; 3],
    pub color_mode: ColorCodeMode,
    pub view_mode: PeelViewMode,
    pub peel_factor: f32,
    pub parts: Vec<PartNode>,
    pub units: Vec<ManufacturingUnit>,
    pub rollup: AssemblyRollup,
}

impl AssemblyGraph {
    /// Opening a legacy solitary body in Interior mode could hide every
    /// surface. Preserve any explicit cut while normalizing assembly views.
    pub fn available_view(&self, requested: PeelViewMode) -> PeelViewMode {
        if self.parts.len() <= 1 && matches!(requested, PeelViewMode::Peel | PeelViewMode::Interior)
            || requested == PeelViewMode::Interior
                && self.parts.iter().all(|p| p.metrics.is_outer_cover)
        {
            PeelViewMode::Full
        } else {
            requested
        }
    }

    pub fn invalid_solids(&self) -> usize {
        self.parts
            .iter()
            .filter(|p| {
                p.assigned_process != ProcessKind::StandardHardware
                    && !p.metrics.printable_solid()
            })
            .count()
    }

    pub fn unit_priced(&self, unit: &ManufacturingUnit) -> bool {
        !unit.part_ids.is_empty() && unit.part_ids.iter().all(|id| {
            self.part_by_id(id).is_some_and(|p| p.metrics.printable_solid())
        })
    }

    /// Recompute every unit's amortized cost at `self.batch_qty` and top-level `AssemblyRollup`.
    pub fn recompute_rollup(&mut self) {
        let batch = self.batch_qty.max(1) as f64;
        let mut total_unit_cost = 0.0f64;
        let mut total_tooling = 0.0f64;
        let mut committed = 0usize;
        let mut exploring = 0usize;
        let mut pending = 0usize;
        let mut remaining_by_proc: HashMap<String, usize> = HashMap::new();

        // Refresh amortized Mold option quote on every part cleanly when batch_qty changes!
        for p in &mut self.parts {
            p.refresh_colors();
            p.current_price = None;
            let unit = p.price_at(ProcessKind::Mold, batch, false).0;
            if let Some(mopt) = p
                .options
                .iter_mut()
                .find(|o| o.process == ProcessKind::Mold)
            {
                mopt.unit_cost_cny = unit;
            }
            match p.decision_state {
                DecisionState::Committed => committed += 1,
                DecisionState::Exploring => {
                    exploring += 1;
                    *remaining_by_proc
                        .entry(p.assigned_process.short_tag().to_string())
                        .or_insert(0) += 1;
                }
                DecisionState::Pending => {
                    pending += 1;
                    *remaining_by_proc
                        .entry(p.assigned_process.short_tag().to_string())
                        .or_insert(0) += 1;
                }
            }
        }

        for u in &mut self.units {
            let mut u_committed = 0usize;
            let mut u_piece_cost = 0.0f64;
            if let Some(first) = u
                .part_ids
                .first()
                .and_then(|id| self.parts.iter().find(|p| p.part_id == *id))
            {
                u.process = first.assigned_process;
            }
            let mut u_tool = 0.0f64;
            u.part_ids
                .retain(|pid| self.parts.iter().any(|p| p.part_id == *pid));
            for pid in &u.part_ids {
                if let Some(part) = self.parts.iter_mut().find(|p| p.part_id == *pid) {
                    if part.decision_state == DecisionState::Committed {
                        u_committed += 1;
                    }
                    let (cost, tool) = part.price_at(
                        part.assigned_process,
                        batch,
                        u.locked_indivisible && u.part_ids.len() > 1,
                    );
                    part.current_price = part.metrics.printable_solid().then_some([cost, tool]);
                    u_piece_cost += cost;
                    u_tool += tool;
                }
            }
            let u_cost = u_piece_cost;
            u.committed_count = u_committed;
            u.total_count = u.part_ids.len();
            u.unit_cost_cny = (u_cost * 100.0).round() / 100.0;
            u.tooling_cost_cny = (u_tool * 100.).round() / 100.;
            // Confirmations do not imply that artifacts exist or passed checks.
            u.deliverable_ready = false;
            u.deliverable_label = format!(
                "{} · 已确认 {}/{}",
                u.process.display_label(),
                u_committed,
                u.total_count
            );
            total_unit_cost += u.unit_cost_cny;
            total_tooling += u.tooling_cost_cny;
        }
        self.units.retain(|u| !u.part_ids.is_empty());

        let total_parts = self.parts.len();
        let progress_pct = if total_parts == 0 {
            0
        } else {
            ((committed as f64 / total_parts as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8
        };
        let locked_atomic_count = self.units.iter().filter(|u| u.locked_indivisible).count();

        self.rollup = AssemblyRollup {
            total_parts,
            committed_parts: committed,
            exploring_parts: exploring,
            pending_parts: pending,
            progress_pct,
            unit_count: self.units.len(),
            locked_atomic_count,
            remaining_by_process: remaining_by_proc,
            total_unit_cost_cny: (total_unit_cost * 100.0).round() / 100.0,
            total_tooling_cny: (total_tooling * 100.).round() / 100.,
        };
    }

    /// Units sorted descending by unit cost share (80/20 Pareto allocator view, `LD-18`).
    pub fn units_sorted_by_cost(&self) -> Vec<(usize, &ManufacturingUnit, u8)> {
        let total = self.rollup.total_unit_cost_cny.max(0.01);
        let mut indexed: Vec<(usize, &ManufacturingUnit, u8)> = self
            .units
            .iter()
            .enumerate()
            .map(|(i, u)| {
                let pct = ((u.unit_cost_cny / total) * 100.0)
                    .round()
                    .clamp(0.0, 100.0) as u8;
                (i, u, pct)
            })
            .collect();
        indexed.sort_by(|a, b| {
            b.1.unit_cost_cny
                .partial_cmp(&a.1.unit_cost_cny)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        indexed
    }

    /// Compute cost-heatmap RGBA for a part based on its parent unit's cost share (`LD-18`).
    pub fn part_cost_heatmap_rgba(&self, part: &PartNode) -> [f32; 4] {
        let total = self.rollup.total_unit_cost_cny.max(1.0);
        let u_cost = self
            .units
            .iter()
            .find(|u| u.unit_id == part.unit_id)
            .map_or(part.active_unit_cost(), |u| u.unit_cost_cny);
        let share = (u_cost / total).clamp(0.0, 1.0) as f32;
        // Cool slate-blue (low cost) -> amber (mid cost) -> vivid coral-orange (top cost driver!)
        if share > 0.35 {
            [0.95, 0.36, 0.28, 1.0]
        } else if share > 0.16 {
            [0.94, 0.68, 0.24, 1.0]
        } else if share > 0.06 {
            [0.34, 0.72, 0.86, 1.0]
        } else {
            [0.44, 0.50, 0.60, 1.0]
        }
    }

    /// Percentages use largest remainders to keep the visible total at 100%.
    pub fn process_shares(&self) -> [u8; 6] {
        let bq = self.batch_qty.max(1) as f64;
        let mut proc_sums = [0.0f64; 6];
        for p in &self.parts {
            let combined = self
                .units
                .iter()
                .any(|u| u.unit_id == p.unit_id && u.locked_indivisible && u.part_ids.len() > 1);
            let idx = match p.assigned_process {
                ProcessKind::Mold => 0,
                ProcessKind::Cnc => 1,
                ProcessKind::SlsMjf => 2,
                ProcessKind::Fdm => 3,
                ProcessKind::Sla => 4,
                ProcessKind::StandardHardware => 5,
            };
            proc_sums[idx] += p.price_at(p.assigned_process, bq, combined).0;
        }
        let sum = proc_sums.iter().sum::<f64>();
        if sum <= 0. {
            return [0; 6];
        }
        let exact = proc_sums.map(|cost| cost * 100. / sum);
        let mut pct = exact.map(|v| v.floor() as u8);
        let mut order = [0usize, 1, 2, 3, 4, 5];
        order.sort_by(|&a, &b| exact[b].fract().total_cmp(&exact[a].fract()));
        let missing = 100usize.saturating_sub(pct.iter().map(|v| *v as usize).sum::<usize>());
        for &i in order.iter().take(missing) {
            pct[i] += 1;
        }
        pct
    }

    /// All three curves run exactly the plans that the strategy buttons would
    /// apply, including process exclusions and indivisible units. Pre-aggregate
    /// the three price terms so evaluating a quantity is constant-time.
    pub fn compute_tco_analysis(
        &self,
        strategy: GlobalStrategy,
        rules: AssignmentRules,
    ) -> TcoAnalysis {
        let grouped = self
            .parts
            .iter()
            .map(|p| {
                self.units
                    .iter()
                    .any(|u| u.unit_id == p.unit_id && u.locked_indivisible && u.part_ids.len() > 1)
            })
            .collect::<Vec<_>>();
        let quote = |s| {
            let plan = self.strategy_plan(s, rules);
            let valid = plan.is_ok();
            let plan = plan.unwrap_or_default();
            let mut rates = Vec::new();
            let (mut piece, mut mold, mut tool) = (0., 0., 0.);
            let mut capacities = std::collections::BTreeMap::<u32, f64>::new();
            for ((p, (_, k)), combined) in self.parts.iter().zip(plan).zip(&grouped) {
                let (price, t) = p.base_rates(k, *combined);
                let capacity = if k == ProcessKind::Mold {
                    p.mold_capacity
                } else {
                    0
                };
                tool += solid_domain::pricing::quote(
                    k == ProcessKind::Mold,
                    price,
                    t,
                    capacity,
                    self.batch_qty as f64,
                )
                .1;
                if t > 0. {
                    *capacities.entry(capacity).or_default() += t;
                }
                if k == ProcessKind::Mold {
                    mold += price;
                } else {
                    piece += price;
                }
                rates.push((k == ProcessKind::Mold, price, t, capacity));
            }
            let exact = move |q: f64| {
                rates
                    .iter()
                    .map(|&(is_mold, base, t, capacity)| {
                        solid_domain::pricing::quote(is_mold, base, t, capacity, q).0
                    })
                    .sum::<f64>()
            };
            // Locate the crossing of the underlying curves before rounding.
            // Every displayed data point uses the per-line rounded prices.
            let timed = capacities.into_iter().collect::<Vec<_>>();
            let trend = move |q: f64| {
                let batch_tools = timed
                    .iter()
                    .map(|(capacity, base)| base * solid_domain::mold_inputs::sets(*capacity, q))
                    .sum::<f64>();
                piece * solid_geometry::machining::quantity_factor(q)
                    + mold
                    + batch_tools / q.max(1.)
            };
            (exact, trend, tool, valid)
        };
        let (eval_zero, z_trend, _, zero_ok) = quote(GlobalStrategy::ZeroMold);
        let (eval_hybrid, h_trend, _, hybrid_ok) = quote(GlobalStrategy::HybridOptimal);
        let (eval_steel, s_trend, steel_tool, steel_ok) = quote(GlobalStrategy::AllSteel);
        // Only mark a crossover when a real ordering change occurs. Equality
        // for identical plans, and an advantage across the range, have none.
        let mut alu_beats_zero = 0;
        let mut steel_beats_alu = 0;
        let mut prev = [0., 0.];
        for q in 50..=5000 {
            let n = q as f64;
            let next = [h_trend(n) - z_trend(n), s_trend(n) - h_trend(n)];
            if zero_ok && hybrid_ok && prev[0] > 1e-6 && next[0] <= 0. && alu_beats_zero == 0 {
                alu_beats_zero = q;
            }
            if hybrid_ok && steel_ok && prev[1] > 1e-6 && next[1] <= 0. && steel_beats_alu == 0 {
                steel_beats_alu = q;
            }
            prev = next;
        }
        let mut samples = vec![
            50, 80, 120, 199, 200, 350, 600, 999, 1000, 1800, 3000, 3001, 4999, 5000,
        ];
        for q in [self.batch_qty, alu_beats_zero, steel_beats_alu] {
            if (50..=5000).contains(&q) {
                samples.push(q);
            }
        }
        samples.sort_unstable();
        samples.dedup();
        let points = samples
            .into_iter()
            .map(|qty| TcoBatchPoint {
                qty,
                zero_mold_tco: eval_zero(qty as f64),
                hybrid_alu_tco: eval_hybrid(qty as f64),
                all_steel_tco: eval_steel(qty as f64),
            })
            .collect();
        let bq = self.batch_qty.max(1) as f64;
        let z_at = eval_zero(bq);
        let h_at = eval_hybrid(bq);
        let s_at = eval_steel(bq);
        let active_tco = self.rollup.total_unit_cost_cny;
        let active_tool = self.rollup.total_tooling_cny;

        let pareto = self.units_sorted_by_cost();
        let top2 = pareto
            .iter()
            .take(2)
            .map(|x| x.2 as u16)
            .sum::<u16>()
            .min(100) as u8;

        let process_share_pct = self.process_shares();

        // Budget and safety are supplied by the current goal and load analysis.
        let target_budget = 0.0;
        let safety_factor = 0.0;

        TcoAnalysis {
            unpriced: self.invalid_solids(),
            batch_qty: self.batch_qty,
            strategy,
            points,
            available: [zero_ok, hybrid_ok, steel_ok],
            active_unit_tco_cny: active_tco,
            active_tooling_cny: active_tool,
            zero_mold_tco_at_batch: z_at,
            hybrid_tco_at_batch: h_at,
            steel_tco_at_batch: s_at,
            steel_tooling_cny: steel_tool,
            tooling_saved_vs_steel_cny: (steel_tool - active_tool).max(0.0),
            target_budget_cny: target_budget,
            safety_factor,
            alu_beats_zero_qty: alu_beats_zero,
            steel_beats_alu_qty: steel_beats_alu,
            steel_floor_5k_cny: eval_steel(5000.0).round(),
            top2_cost_share_pct: top2,
            process_share_pct,
        }
    }

    pub fn part_by_id(&self, id: &str) -> Option<&PartNode> {
        self.parts.iter().find(|p| p.part_id == id)
    }

    pub fn part_by_id_mut(&mut self, id: &str) -> Option<&mut PartNode> {
        self.parts.iter_mut().find(|p| p.part_id == id)
    }
}
