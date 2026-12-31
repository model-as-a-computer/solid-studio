//! Cancellable, full-scale FDM previews. Manufacturing files belong to the engine.
use crate::cad_loader::{TriMesh,digest_bytes,file_digest};
use crate::model::{BeadRoleCounts, BeadsFile, FabSliceSummary};
use crate::paths;
use solid_fab::Mesh;
use makepad_widgets::SignalToUI;
use std::path::PathBuf;
#[cfg(test)]
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct SliceParams {
    pub layer_height_mm: f32,
    pub nozzle_mm: f32,
    pub infill_pct: f32,
    pub infill_pattern: String,
    pub wall_loops: u32,
    pub support_enabled: bool,
    #[serde(default)]
    pub tree_support: bool,
}

impl Default for SliceParams {
    fn default() -> Self {
        Self {
            layer_height_mm: 0.20,
            nozzle_mm: 0.40,
            infill_pct: 30.0,
            infill_pattern: "gyroid".to_string(),
            wall_loops: 4,
            support_enabled: true,
            tree_support: false,
        }
    }
}

/// The indexed mesh digest includes subshape, world transform and edits.
#[derive(Clone,Debug,PartialEq,Eq,Hash)]
pub struct SliceCacheKey {
    pub signature:String,
    pub mesh_sha256:String,
    pub material:String,
    pub orientation_deg:u16,
}

impl SliceCacheKey {
    pub fn new(
        id: &str, mesh: &std::path::Path, source: &str, params: &SliceParams,
        material: &str, printer: &str, orientation_deg: u16,
    ) -> Result<Self, String> {
        let digest = file_digest(mesh)?;
        Self::from_digest(id, &digest, source, params, material, printer, orientation_deg)
    }

    /// All three presets compare the same verified mesh as the active preview.
    pub(crate) fn from_digest(
        id: &str, digest: &str, source: &str, params: &SliceParams,
        material: &str, printer: &str, orientation_deg: u16,
    ) -> Result<Self, String> {
        let encoded = serde_json::to_vec(&(
            "studio-fab-5", id, source, digest, params, material, printer, orientation_deg,
        )).map_err(|e| e.to_string())?;
        Ok(Self {
            signature: digest_bytes(&encoded),
            mesh_sha256: digest.to_owned(),
            material: material.to_owned(),
            orientation_deg,
        })
    }
}

pub enum FabWorkEvent {
    Stage { gen: u64, stage: solid_fab::SliceStage },
    SliceDone {
        gen: u64,
        cache_key: SliceCacheKey,
        part_id: String,
        result: Result<Box<(BeadsFile, FabSliceSummary)>, String>,
    },

}

enum FabWorkCmd {
    Slice {
        gen: u64,
        cache_key: SliceCacheKey,
        part_id: String,
        part_name: String,
        meshbin_path: PathBuf,
        params: SliceParams,
    },
    Shutdown,
}

/// A single preview worker. A changed generation interrupts Fab's planner
/// and writer as well as discarding superseded queued requests.
pub struct FabWorker {
    cmd_tx: Sender<FabWorkCmd>,
    event_rx: Receiver<FabWorkEvent>,
    latest_slice_gen: Arc<AtomicU64>,
}

impl Default for FabWorker {
    fn default() -> Self {
        Self::start()
    }
}

impl FabWorker {
    pub fn start() -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel::<FabWorkCmd>();
        let (event_tx, event_rx) = mpsc::channel::<FabWorkEvent>();
        let latest_slice_gen = Arc::new(AtomicU64::new(0));
        let slice_gen_bg = Arc::clone(&latest_slice_gen);

        let _ = std::thread::Builder::new()
            .name("solid-studio-fab-worker".into())
            .spawn(move || {
                while let Ok(cmd) = cmd_rx.recv() {
                    match cmd {
                        FabWorkCmd::Shutdown => break,
                        FabWorkCmd::Slice {
                            gen,
                            cache_key,
                            part_id,
                            part_name,
                            meshbin_path,
                            params,
                        } => {
                            let cancelled = || gen != slice_gen_bg.load(Ordering::Acquire);
                            if cancelled() {
                                continue;
                            }
                            let result = match TriMesh::read_hashed_meshbin(&meshbin_path) {
                                Some((trimesh, digest)) => {
                                    if cancelled() {
                                        continue;
                                    }
                                    if digest != cache_key.mesh_sha256 {
                                        Err(format!("切片时 {part_name} 网格发生变化"))
                                    }else{
                                        let report = |stage| {
                                            if !cancelled() {
                                                let _ = event_tx.send(FabWorkEvent::Stage { gen, stage });
                                                SignalToUI::set_ui_signal();
                                            }
                                        };
                                        run_slice(&part_id, &meshbin_path, &trimesh, &params, &cache_key,
                                            "beads", &cancelled, &report)
                                    }
                                }
                                None => Err(format!("无法读取零件网格 {}", meshbin_path.display())),
                            };
                            if cancelled() {
                                continue;
                            }
                            let _ = event_tx.send(FabWorkEvent::SliceDone {
                                gen,
                                cache_key,
                                part_id,
                                result: result.map(Box::new),
                            });
                            SignalToUI::set_ui_signal();
                        }

                    }
                }
            });

        Self {
            cmd_tx,
            event_rx,
            latest_slice_gen,
        }
    }

    pub fn cancel_pending_slices(&self, new_gen: u64) {
        self.latest_slice_gen.store(new_gen, Ordering::Release);
    }

    pub fn request_slice(
        &mut self,
        gen: u64,
        cache_key: SliceCacheKey,
        part_id: String,
        part_name: String,
        meshbin_path: PathBuf,
        params: SliceParams,
    ) -> Result<(), String> {
        self.latest_slice_gen.store(gen, Ordering::Release);
        if let Err(mpsc::SendError(cmd)) = self.cmd_tx.send(FabWorkCmd::Slice {
            gen,
            cache_key,
            part_id,
            part_name,
            meshbin_path,
            params,
        }) {
            // A previous worker may have terminated. Retry only this new request.
            *self = Self::start();
            self.latest_slice_gen.store(gen, Ordering::Release);
            self.cmd_tx.send(cmd).map_err(|_| "无法启动切片线程")?;
        }
        Ok(())
    }

    pub fn try_recv(&self) -> Result<FabWorkEvent, mpsc::TryRecvError> {
        self.event_rx.try_recv()
    }

    /// Blocking single-event wait used ONLY during `--remote` CLI bootstrap or unit tests.
    pub fn recv_blocking(&self) -> Option<FabWorkEvent> {
        self.event_rx.recv().ok()
    }
}

impl Drop for FabWorker {
    fn drop(&mut self) {
        self.latest_slice_gen.fetch_add(1, Ordering::Release);
        let _ = self.cmd_tx.send(FabWorkCmd::Shutdown);
    }
}

pub(crate) fn preflight(id:&str,path:&std::path::Path,mesh:&TriMesh,params:&SliceParams,key:&SliceCacheKey)
    ->Result<(BeadsFile,FabSliceSummary),String>{
    // A simultaneous foreground preview of this part uses a different directory.
    run_slice(id,path,mesh,params,key,"preflight",&|| false,&|_| {})
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_slice(id:&str,path:&std::path::Path,mesh:&TriMesh,params:&SliceParams,key:&SliceCacheKey,scope:&str,
    cancelled:&(dyn Fn()->bool + Sync), report: &dyn Fn(solid_fab::SliceStage))
    ->Result<(BeadsFile,FabSliceSummary),String>{
    let mut input=Mesh::default();
    for (i, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        if i % 4096 == 0 && cancelled() { return Err("切片已取消".into()); }
        let base=input.verts.len() as u32;
        input.verts.extend(tri.map(|i|mesh.positions[i as usize].map(f64::from)));
        input.tris.push([base,base+1,base+2]);
    }
    let dir=paths::v2_cache_dir().join(scope).join(&key.signature);
    let req=solid_fab::FabSliceRequest{part_id:id,input_mesh_path:path,out_dir:&dir,
        layer_height_mm:params.layer_height_mm,nozzle_mm:params.nozzle_mm,infill_pct:params.infill_pct,
        infill_pattern:&params.infill_pattern,wall_loops:params.wall_loops as usize,support_enabled:params.support_enabled};
    let r=solid_fab::preview_with_support_style(&req,input,&key.material,key.orientation_deg,params.tree_support,cancelled,report)?;
    if cancelled(){return Err("切片已取消".into());}
    let bytes=std::fs::read(&r.beads_path).map_err(|e|e.to_string())?;
    if digest_bytes(&bytes)!=r.beads_sha256{return Err("切片校验失败".into());}
    let beads=BeadsFile::from_bytes(&bytes).ok_or("无效的 SBD1 切片")?;
    if beads.layer_count!=r.layer_count || beads.segments.len()!=r.total_moves as usize{
        return Err("切片与引擎层数、路径不符".into());
    }
    let c=r.role_counts;
    let role_counts=BeadRoleCounts{outer_wall:c.outer_wall,inner_wall:c.inner_wall,infill:c.infill,
        support:c.support,travel:c.travel,top_bottom:c.top_bottom};
    let summary=FabSliceSummary{part_id:id.into(),beads_path:r.beads_path.into(),beads_sha256:r.beads_sha256,gcode_3mf_path:None,
        layer_count:r.layer_count,total_moves:r.total_moves as usize,layer_height_mm:r.layer_height_mm,
        nozzle_mm:r.nozzle_mm,infill_pct:params.infill_pct,infill_pattern:r.infill_pattern,
        filament_g:r.filament_g,print_time_min:r.print_time_min,material_cost_cny:r.material_cost_cny,
        has_overhang_supports:r.has_overhang_supports,slicer_engine:r.slicer_engine,role_counts};
    Ok((beads,summary))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cad_loader::{load_assembly_local, write_synthetic_test_assembly_stl};

    #[test]
    fn fdm_worker_disconnect_finishes_wait_and_allows_a_real_retry() {
        use crate::state::{FdmPreview, StudioState};
        let input = std::env::temp_dir().join("fdm-worker-retry.stl");
        write_synthetic_test_assembly_stl(&input).unwrap();
        let mut state = StudioState::new();
        state.load_cad_path(&input).unwrap();
        let part = state.selected_part_id.clone();
        state.enter_adapt_process(crate::model::AdaptProcess::Fdm, Some(&part));
        assert!(state.slicing_in_progress());
        // Both peers are dropped, as when a worker exits before replying.
        let disconnected = || FabWorker {
            cmd_tx: mpsc::channel().0,
            event_rx: mpsc::channel().1,
            latest_slice_gen: Arc::new(AtomicU64::new(0)),
        };
        state.fab_worker = disconnected();
        state.poll_live_bridges();
        assert!(matches!(state.fdm_preview(), FdmPreview::Failed(e) if e.contains("线程")));
        state.fdm_review_action();
        assert!(state.slicing_in_progress());
        state.fab_worker = disconnected();
        state.wait_for_pending_fab_jobs();
        assert!(matches!(state.fdm_preview(), FdmPreview::Failed(e) if e.contains("线程")));
        state.fdm_review_action();
        state.wait_for_pending_fab_jobs();
        assert!(state.current_fdm_slice(), "{}", state.status_toast);
        std::fs::remove_file(input).unwrap();
    }

    #[test]
    fn real_makepad_fab_slicer_produces_sbd1_gyroid_beads_on_synthetic_stl() {
        let tmp = std::env::temp_dir().join("solid_studio_v2_fab_beads_test.stl");
        write_synthetic_test_assembly_stl(&tmp).unwrap();
        let graph = load_assembly_local(&tmp, 200).unwrap();
        let bracket = graph
            .parts
            .iter()
            .find(|p| !p.is_purchased())
            .expect("should have non-hardware part");
        let trimesh = TriMesh::read_meshbin(Path::new(&bracket.meshbin_path))
            .expect("meshbin should exist");

        let p=SliceParams::default();
        let path=Path::new(&bracket.meshbin_path);
        let key=SliceCacheKey::new(&bracket.part_id,path,"fixture",&p,"PETG-CF","bambu_x1c",0).unwrap();
        let (beads, summary) = run_slice(&bracket.part_id,path,&trimesh,&p,&key,"beads",&|| false,&|_| {})
        .expect("makepad-fab-toolpath should slice arbitrary STL cleanly");

        assert!(
            beads.layer_count >= 10,
            "expected >= 10 layers, got {}",
            beads.layer_count
        );
        assert!(summary.role_counts.outer_wall > 0, "must have real outer wall beads");
        assert!(summary.role_counts.infill > 0, "must have real Gyroid infill beads");
        assert!(summary.role_counts.travel > 0, "must have real travel lines");

        let roundtrip = BeadsFile::from_bytes(&beads.to_bytes()).expect("SBD1 round-trip");
        assert_eq!(roundtrip.segments.len(), beads.segments.len());
        assert_eq!(roundtrip.layer_count, beads.layer_count);
        let mut counts=vec![0u32;beads.layer_count as usize];
        for seg in roundtrip.segments.iter(){
            let next=&mut counts[seg.layer_idx as usize];
            assert_eq!(seg.move_in_layer,*next);
            *next+=1;
        }
        assert_eq!(counts,roundtrip.layer_move_counts);
        assert_eq!(roundtrip.layer_move_counts,beads.layer_move_counts);

        assert!(summary.beads_path.is_file());
        let _ = std::fs::remove_file(&tmp);
    }
}


#[test]
fn sbd1_expands_dense_layers_without_changing_the_wire_format() {
    use crate::model::BeadSeg;
    let mut stream=BeadsFile{
        version:1,layer_count:2,layer_height_mm:0.2,nozzle_mm:0.4,
        ..Default::default()
    };
    let segments = std::sync::Arc::make_mut(&mut stream.segments);
    for i in 0..=65539 {
        segments.push(BeadSeg{move_in_layer:i,..Default::default()});
    }
    segments.push(BeadSeg{layer_idx:1,..Default::default()});
    let mut bytes=stream.to_bytes();
    assert_eq!(bytes.len(),48+65541*40);
    let file=BeadsFile::from_bytes(&bytes).unwrap();
    assert_eq!(file.moves_in_layer(1),65540);
    assert_eq!(file.moves_in_layer(2),1);
    assert_eq!(file.segments[65539].move_in_layer,65539);
    assert_eq!(file.to_bytes(),bytes);
    bytes[48+65538*40+34]=0;
    assert!(BeadsFile::from_bytes(&bytes).is_none());
    bytes[48+65538*40+34]=255;
    bytes.push(0);
    assert!(BeadsFile::from_bytes(&bytes).is_none());
}
