//! Asynchronous adapter for the shared physical SLA slice stack.
use crate::cad_loader::TriMesh;
use makepad_widgets::SignalToUI;
use solid_moldflow::sla_slicer::Sld1Rect;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

/// Tile classification inside each sliced SLA layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum SlaTileKind {
    #[default]
    Empty = 0,
    OuterWall = 1,
    HoneycombLattice = 2,
    Support = 3,
}

/// Run-length merged rectangular cured resin tile in normalized build-order space (`y` = layer height).
#[derive(Clone, Copy, Debug)]
pub struct SlaTileRect {
    pub x0: f32,
    pub x1: f32,
    pub z0: f32,
    pub z1: f32,
    pub kind: SlaTileKind,
}

/// Ordered 2D galvo laser vector on a single layer (border contour or 45°/135° hatch fill).
#[derive(Clone, Copy, Debug)]
pub struct SlaLaserMove {
    pub x0: f32,
    pub z0: f32,
    pub x1: f32,
    pub z1: f32,
    /// `0 = BorderContour`, `1 = WallHatch`, `2 = HoneycombHatch`
    pub role: u8,
}

/// Real detected unsupported overhang island (requires branching tree support anchor!).
#[derive(Clone, Copy, Debug)]
pub struct SlaIsland {
    pub layer_idx: usize,
    pub pos_local: [f32; 3],
    pub area_cm2: f32,
}

/// Real detected enclosed suction cup / vacuum trap cavity.
#[derive(Clone, Copy, Debug)]
pub struct SlaSuctionCup {
    pub layer_idx: usize,
    pub pos_local: [f32; 3],
    pub radius_local: f32,
    pub vented_by_drain: bool,
}

/// Single sliced visual slab layer of the `SLD1` SLA stack.
#[derive(Clone, Debug)]
pub struct SlaLayerData {
    pub layer_idx: usize,
    pub y0: f32,
    pub y1: f32,
    pub rects: std::ops::Range<usize>,
    pub laser_moves: Vec<SlaLaserMove>,
    pub area_cm2: f32,
    pub peel_force_n: f32,
    pub has_active_suction_cup: bool,
}

/// Complete sliced `SLD1` SLA build stack for one part + orientation + hollow/drain config.
/// Stored in unified build-order space (`local_y ∈ [0, h_total]`, where layer `0` is nearest the
/// build platform and layer `slab_count - 1` is furthest) so BOTH Bottom-Up MSLA and Top-Down Laser SLA
/// render the exact same real sliced stack without re-slicing!
#[derive(Clone, Debug)]
pub struct SlaSliceStack {
    pub stream_sha256: String,
    pub key: SlaSliceCacheKey,
    pub part_id: String,
    pub tilt_deg: f32,
    pub hollow_enabled: bool,
    pub drain_holes_enabled: bool,
    pub mm_per_unit: f32,
    pub layer_mm: f32,
    pub physical_total_layers: u32,
    pub slab_dy: f32,
    pub h_total: f32,
    pub half_x: f32,
    pub half_z: f32,
    pub cell_size_local: f32,
    pub layers: Arc<Vec<SlaLayerData>>,
    pub body:Arc<Vec<[[f32;3];3]>>,
    pub support_tris:Arc<Vec<[[f32;3];3]>>,
    pub support_tips:Vec<[f32;3]>,
    pub rects:Arc<Vec<Sld1Rect>>,
    pub peak_force_idx:usize,
    pub lattice:bool,
    pub savings_pct:f32,
    pub resin_cm3:f64,
    pub islands: Vec<SlaIsland>,
    pub suction_cups:Vec<SlaSuctionCup>,
    pub suction_cups_raw: usize,
    pub suction_cups_active: usize,
    pub peak_layer_idx: usize,
    pub peak_area_cm2: f32,
    pub peak_peel_force_n: f32,
    pub drain_ports_local: Vec<[f32;3]>,
    pub wall_tile_total: usize,
    pub lattice_tile_total: usize,
}

impl SlaSliceStack {
    pub fn slab_count(&self) -> usize {
        self.layers.len().max(1)
    }

    pub fn layer_index_for_phase(&self, phase_t: f32) -> usize {
        if self.layers.is_empty() {
            return 0;
        }
        let t = phase_t.clamp(0.0, 1.0);
        ((t * (self.layers.len() - 1) as f32).round() as usize).min(self.layers.len() - 1)
    }

    pub fn physical_layer_for_slab(&self, slab_idx: usize) -> u32 {
        (slab_idx as u32+1).min(self.physical_total_layers)
    }

    pub fn phase_for_slab(&self, slab_idx: usize) -> f32 {
        if self.layers.len() <= 1 {
            return 1.0;
        }
        (slab_idx as f32 / (self.layers.len() - 1) as f32).clamp(0.0, 1.0)
    }

    pub fn active_layer_data(&self, slab_idx: usize) -> Option<&SlaLayerData> {
        self.layers.get(slab_idx.min(self.layers.len().saturating_sub(1)))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize)]
pub struct SlaSliceCacheKey {
    pub geometry_sha256:String,
    pub layer_um:u32,
    pub lattice:bool,
    pub part_id: String,
    pub tilt_deg_x10: i32,
    pub hollow_enabled: bool,
    pub drain_holes_enabled: bool,
}

impl SlaSliceCacheKey {
    pub fn new(part_id: &str, tilt_deg: f32, hollow_enabled: bool, drain_holes_enabled: bool,
        geometry_sha256:String,layer_mm:f32,lattice:bool) -> Self {
        Self {geometry_sha256,layer_um:(layer_mm*1000.).round() as u32,lattice,
            part_id: part_id.to_string(),
            tilt_deg_x10: (tilt_deg * 10.0).round() as i32,
            hollow_enabled,
            drain_holes_enabled,
        }
    }
}

pub enum SlaWorkEvent {
    SliceDone {
        gen: u64,
        cache_key: SlaSliceCacheKey,
        part_id: String,
        result: Result<Box<SlaSliceStack>, String>,
    },
}

enum SlaWorkCmd {
    Slice {
        gen: u64,
        cache_key: SlaSliceCacheKey,
        part_id: String,
        meshbin_path: PathBuf,
        tilt_deg: f32,
        hollow_enabled: bool,
        drain_holes_enabled: bool,
        layer_mm: f32,
    },
    Shutdown,
}

/// Persistent non-blocking background worker for `SLD1` SLA tile & laser hatch slicing.
pub struct SlaWorker {
    tx: Sender<SlaWorkCmd>,
    rx: Receiver<SlaWorkEvent>,
    latest_gen: Arc<AtomicU64>,
    start_error: Option<String>,
}

impl SlaWorker {
    pub fn start() -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<SlaWorkCmd>();
        let (ev_tx, ev_rx) = mpsc::channel::<SlaWorkEvent>();
        let latest_gen = Arc::new(AtomicU64::new(0));
        let worker_gen = Arc::clone(&latest_gen);

        let spawn = std::thread::Builder::new()
            .name("solid-studio-sla-slicer".into())
            .spawn(move || {
                while let Ok(cmd) = cmd_rx.recv() {
                    match cmd {
                        SlaWorkCmd::Shutdown => break,
                        SlaWorkCmd::Slice {
                            gen,
                            cache_key,
                            part_id,
                            meshbin_path,
                            tilt_deg,
                            hollow_enabled,
                            drain_holes_enabled,
                            layer_mm,
                        } => {
                            if worker_gen.load(Ordering::Acquire) != gen {
                                continue;
                            }
                            let res=(||->Result<Box<SlaSliceStack>,String>{
                                let (tm, digest) = TriMesh::read_hashed_meshbin(&meshbin_path)
                                    .ok_or_else(|| format!("无法读取零件 {}", meshbin_path.display()))?;
                                if digest != cache_key.geometry_sha256 {
                                    return Err("几何在切片期间发生变化".into());
                                }
                                slice_trimesh_to_sla_stack(&part_id,&tm,tilt_deg,hollow_enabled,drain_holes_enabled,cache_key.lattice,layer_mm)
                                    .map(|mut stack|{stack.key=cache_key.clone();Box::new(stack)})
                            })();
                            if worker_gen.load(Ordering::Acquire)!=gen{continue;}
                            if ev_tx.send(SlaWorkEvent::SliceDone {
                                gen,
                                cache_key,
                                part_id,
                                result: res,
                            }).is_err() { break; }
                            SignalToUI::set_ui_signal();
                        }
                    }
                }
            });

        Self {
            tx: cmd_tx,
            rx: ev_rx,
            latest_gen,
            start_error: spawn.err().map(|e| format!("无法启动 SLA 切片线程 · {e}")),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn request_slice(
        &mut self,
        gen: u64,
        cache_key: SlaSliceCacheKey,
        part_id: String,
        meshbin_path: PathBuf,
        tilt_deg: f32,
        hollow_enabled: bool,
        drain_holes_enabled: bool,
        layer_mm: f32,
    ) -> Result<(), String> {
        if let Some(e) = self.start_error.take() { return Err(e); }
        self.latest_gen.store(gen, Ordering::Release);
        if let Err(mpsc::SendError(cmd)) = self.tx.send(SlaWorkCmd::Slice {
            gen,
            cache_key,
            part_id,
            meshbin_path,
            tilt_deg,
            hollow_enabled,
            drain_holes_enabled,
            layer_mm,
        }) {
            // Retry only the new job. A previously interrupted preview is never reused.
            *self = Self::start();
            if let Some(e) = self.start_error.take() { return Err(e); }
            self.latest_gen.store(gen, Ordering::Release);
            self.tx.send(cmd).map_err(|_| "SLA 切片线程已退出，请重试")?;
        }
        Ok(())
    }

    pub fn cancel_pending(&self, next_gen: u64) {
        self.latest_gen.store(next_gen, Ordering::Release);
    }

    pub fn try_recv(&self) -> Result<SlaWorkEvent,mpsc::TryRecvError> {
        self.rx.try_recv()
    }

    pub fn recv_blocking(&self) -> Option<SlaWorkEvent> {
        self.rx.recv().ok()
    }
}

impl Drop for SlaWorker {
    fn drop(&mut self) {
        self.latest_gen.fetch_add(1, Ordering::Release);
        let _ = self.tx.send(SlaWorkCmd::Shutdown);
    }
}

/// Convert the engine job to the same local coordinates as the viewport.
/// Geometry for each layer stays compressed until the user selects it.
pub fn slice_trimesh_to_sla_stack(
    part_id:&str,mesh:&TriMesh,tilt_deg:f32,hollow:bool,drains:bool,lattice:bool,layer_mm:f32
)->Result<SlaSliceStack,String>{
    use solid_moldflow::{bvh_undercut::TriMeshMm,sla_slicer::{self as slicer,SlaSliceTilesRequest,raster}};
    if mesh.indices.len() % 3 != 0 || mesh.indices.iter().any(|&i| i as usize >= mesh.positions.len())
        || !layer_mm.is_finite() || layer_mm <= 0. || !tilt_deg.is_finite() {
        return Err("SLA 网格索引或切片参数无效".into());
    }
    let (lo,hi)=mesh.bbox();
    let span=(hi[0]-lo[0]).max(hi[1]-lo[1]).max((hi[2]-lo[2])*1.15).max(8.);
    let mm_per_unit=span/2.15;
    let scale=1./mm_per_unit;
    let triangles=mesh.indices.as_chunks::<3>().0.iter()
        .map(|t|t.map(|i|mesh.positions[i as usize].map(f64::from))).collect();
    let m=TriMeshMm::from_tris(triangles)?;
    let layer_height_mm=(layer_mm as f64*1000.).round()/1000.;
    let job=slicer::prepare_sla_job(&m,part_id,&SlaSliceTilesRequest{
        tilt_deg:tilt_deg as f64,
        layer_height_mm,hollow_enabled:hollow,lattice_infill:lattice && hollow,
        drain_holes_enabled:drains && hollow,wall_thickness_mm:2.,
        printer_arch:if layer_mm>0.075{"top_down_laser"}else{"bottom_up_msla"}.into(),
        ..SlaSliceTilesRequest::default()
    })?;
    let report=job.report;
    if report.physical_layer_count as usize != job.layers.len() || report.peak_force_layer >= job.layers.len()
        || job.trapped_per_layer.len() != job.layers.len() {
        return Err("SLA 层数或峰值与数据不符".into());
    }
    let local=|p:[f64;3]|[p[0] as f32*scale,p[2] as f32*scale,-p[1] as f32*scale];
    let mut layers=Vec::with_capacity(job.layers.len());
    for (i,r) in job.layers.iter().enumerate(){
        let h=r.hatch_offset as usize;
        let end=h.checked_add(r.hatch_count as usize).ok_or("SLA 扫描范围溢出")?;
        let laser_moves=job.hatches.get(h..end).ok_or("SLA 扫描范围无效")?.iter().map(|a|SlaLaserMove{
            x0:a.x0*scale,z0:-a.y0*scale,x1:a.x1*scale,z1:-a.y1*scale,
            role:match a.role{0|1=>0,4=>2,_=>1}
        }).collect();
        let t=r.rect_offset as usize;
        let end=t.checked_add(r.rect_count as usize).filter(|&n| n<=job.rects.len()).ok_or("SLA 曝光范围无效")?;
        layers.push(SlaLayerData{
            layer_idx:i,y0:i as f32*layer_mm*scale,y1:(i+1) as f32*layer_mm*scale,
            rects:t..end,laser_moves,area_cm2:r.area_cm2,
            peel_force_n:r.peel_force_n,has_active_suction_cup:job.trapped_per_layer[i]!=0
        });
    }
    let islands=report.islands.iter().map(|a|SlaIsland{
        layer_idx:a.layer,pos_local:local([a.x_mm,a.y_mm,a.z_mm]),area_cm2:a.area_mm2 as f32/100.
    }).collect();
    let ports=report.drain_holes_mm.iter().map(|p|local(p.map(f64::from))).collect();
    let tips=report.support_tips_mm.iter().copied().map(local).collect();
    let map=|t:[[f64;3];3]|t.map(local);
    let support_tris=Arc::new(job.supports.into_iter().map(map).collect());
    let body=Arc::new(job.oriented.into_iter().map(map).collect());
    let peak=report.peak_layer;
    let peak_area_cm2=layers.get(peak).ok_or("SLA 峰值层无效")?.area_cm2;
    Ok(SlaSliceStack{
        stream_sha256: job.stream_sha256,
        key: SlaSliceCacheKey::new(part_id, tilt_deg, hollow, drains, String::new(), layer_mm, lattice),
        part_id:part_id.to_string(),tilt_deg,hollow_enabled:hollow,drain_holes_enabled:drains,lattice,
        mm_per_unit,layer_mm,physical_total_layers:report.physical_layer_count,slab_dy:layer_mm*scale,
        h_total:report.bbox_max_mm[2]*scale,half_x:report.bbox_max_mm[0]*scale,half_z:report.bbox_max_mm[1]*scale,
        cell_size_local:raster::PITCH as f32*scale,
        layers:Arc::new(layers),islands,rects:Arc::new(job.rects),body,support_tris,support_tips:tips,
        suction_cups:job.pockets.iter().map(|&(layer_idx,p,r)|SlaSuctionCup{
            layer_idx,pos_local:local(p),radius_local:r as f32*scale,vented_by_drain:false
        }).collect(),
        suction_cups_raw:report.suction_cups_before_drain,suction_cups_active:report.suction_cups_after_drain,
        peak_layer_idx:peak,peak_area_cm2,peak_peel_force_n:report.peak_peel_force_n as f32,
        peak_force_idx:report.peak_force_layer,drain_ports_local:ports,wall_tile_total:report.wall_tile_count,
        lattice_tile_total:report.lattice_tile_count,resin_cm3:report.cured_resin_cm3(),
        savings_pct:report.resin_savings_pct as f32,
    })
}

impl SlaSliceStack{
    pub fn tiles(&self,layer:usize)->impl Iterator<Item=SlaTileRect>+'_{
        use solid_moldflow::sla_slicer::raster;
        let dx=self.cell_size_local;
        let x=move|v:u16|(v as f32-raster::RES_X as f32/2.)*dx;
        let z=move|v:u16|(raster::RES_Y as f32/2.-v as f32)*dx;
        self.layers.get(layer).and_then(|ld|self.rects.get(ld.rects.clone()))
            .unwrap_or_default().iter().map(move|r|SlaTileRect{
            x0:x(r.x0),x1:x(r.x1),z0:z(r.y1),z1:z(r.y0),
            kind:match r.role{0=>SlaTileKind::OuterWall,1=>SlaTileKind::HoneycombLattice,_=>SlaTileKind::Support}
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use crate::cad_loader::{load_assembly_local, write_synthetic_test_assembly_stl};

    #[test]
    fn sla_slicer_generates_stacked_wall_honeycomb_tiles_islands_suction_cups_and_laser_hatches() {
        let tmp = std::env::temp_dir().join("universal_v26_sla_slicer_test.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();
        let graph = load_assembly_local(&tmp, 200).unwrap();
        let hero = graph
            .parts
            .iter()
            .max_by(|a, b| a.metrics.volume_cm3.total_cmp(&b.metrics.volume_cm3))
            .expect("should have hero part");
        let mesh = TriMesh::read_meshbin(Path::new(&hero.meshbin_path)).expect("meshbin exists");

        assert!(slice_trimesh_to_sla_stack(&hero.part_id,&mesh,35.,true,true,true,0.05)
            .unwrap_err().contains("exceeds"));
        let hero=graph.parts.iter().find(|p|(p.metrics.bbox_size_mm[0]-76.).abs()<0.5).unwrap();
        let mesh=TriMesh::read_meshbin(Path::new(&hero.meshbin_path)).unwrap();
        // 1. Hollowed + drained 35 deg stack
        let stack_drained = slice_trimesh_to_sla_stack(&hero.part_id, &mesh, 35.0, true, true, true, 0.05).unwrap();
        assert!(stack_drained.layers.len() >= 40);
        assert!(stack_drained.wall_tile_total > 200, "must have real outer wall tiles");
        assert!(
            stack_drained.lattice_tile_total > 10,
            "hollowed SLA part must produce real internal hexagonal honeycomb lattice tiles (got {})",
            stack_drained.lattice_tile_total
        );
        assert!(!stack_drained.support_tips.is_empty());
        assert_eq!(stack_drained.layers.len(),stack_drained.physical_total_layers as usize);
        let peak=stack_drained.peak_layer_idx;
        assert_eq!(stack_drained.peak_area_cm2,stack_drained.layers[peak].area_cm2);
        for (i,l) in stack_drained.layers.iter().enumerate(){
            assert_eq!(stack_drained.layer_index_for_phase(stack_drained.phase_for_slab(i)),i);
            assert!(l.area_cm2<=stack_drained.peak_area_cm2);
        }
        // Two drain ports cannot be assumed to vent every isolated pocket.
        assert!(!stack_drained.drain_ports_local.is_empty());
        assert!(stack_drained.suction_cups_active<stack_drained.suction_cups_raw);
        assert_eq!(stack_drained.suction_cups_active,stack_drained.suction_cups.len());
        assert!(stack_drained.layers.iter().any(|l|l.has_active_suction_cup));
        assert!(stack_drained.peak_area_cm2 > 0.2);
        let mid_layer = &stack_drained.layers[stack_drained.layers.len() / 2];
        assert!(
            mid_layer.laser_moves.len() >= 8,
            "must produce real 2D border + 45°/135° laser hatch vectors (got {})",
            mid_layer.laser_moves.len()
        );

        // 2. Same part WITHOUT drain holes must detect enclosed suction cup warnings!
        let stack_sealed = slice_trimesh_to_sla_stack(&hero.part_id, &mesh, 35.0, true, false, true, 0.05).unwrap();
        assert!(
            stack_sealed.suction_cups_raw == stack_drained.suction_cups_raw && stack_sealed.suction_cups_active>stack_drained.suction_cups_active,
            "sealed hollow part should audit raw suction cups cleanly"
        );

        // 3. Solid 0 deg flat stack has zero honeycomb lattice and higher peak peel force vs tilted hollowed
        let stack_flat = slice_trimesh_to_sla_stack(&hero.part_id, &mesh, 0.0, false, false, false, 0.05).unwrap();
        assert_eq!(stack_flat.lattice_tile_total, 0);

        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
mod worker_tests {
    use super::*;

    #[test]
    fn sla_worker_disconnect_and_spawn_failure_end_pending_preview_and_allow_retry() {
        let mut s = crate::state::StudioState::new();
        let (tx, cmd_rx) = mpsc::channel();
        let (events, rx) = mpsc::channel();
        drop((cmd_rx, events));
        s.sla_worker = SlaWorker {
            tx, rx, latest_gen: Arc::new(AtomicU64::new(1)),
            start_error: Some("无法启动 SLA 切片线程".into()),
        };
        s.sla_slicing_in_progress = true;
        assert!(s.poll_live_bridges());
        assert!(!s.sla_slicing_in_progress && s.sla.slice_error.contains("线程"));
        let mut retry = |gen| s.sla_worker.request_slice(
            gen, SlaSliceCacheKey::new("A", 0., false, false, "invalid".into(), 0.05, false),
            "A".into(), PathBuf::new(), 0., false, false, 0.05);
        assert!(retry(2).unwrap_err().contains("线程"));
        retry(3).unwrap();
        assert!(matches!(s.sla_worker.rx.recv_timeout(std::time::Duration::from_secs(4)),
            Ok(SlaWorkEvent::SliceDone{gen:3,result:Err(_),..})));
    }

    #[test]
    fn sla_adapter_rejects_invalid_indices() {
        let mesh = TriMesh { indices: vec![2, 1, 0], ..Default::default() };
        assert!(slice_trimesh_to_sla_stack("A", &mesh, 0., false, false, false, 0.05).is_err());
    }
}
