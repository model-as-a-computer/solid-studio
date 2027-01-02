//! Studio 3D viewport. Each manufacturing process owns its scene geometry.
//! The shared widget manages the camera, GPU resources, scene dispatch and overlays.

use crate::cad_loader::TriMesh;
#[path="motion_view.rs"]
mod motion_view;
#[path="snap_view.rs"]
mod snap_view;
#[path="fit_view.rs"]
mod fit_view;
mod assembly;
mod printing;
mod molding;
mod machining;
mod resin;
mod engineering;
mod primitives;
use primitives::*;
mod resin_geometry;
#[cfg(test)]
pub use resin_geometry::count_support_mesh_penetrations;
pub use resin_geometry::{
    SliceSegment3D,
    slice_mesh_plane_segments,
    SlaSupportCheckedPack,
    build_mesh_anchored_sla_supports_checked,
    build_mesh_anchored_sla_supports,
    ExactScanlineRows,
    slice_exact_2d_intervals,
    build_exact_laser_hatch_moves,
};
use resin_geometry::{
    sla_local,
    sla_model, faceted_mesh,
    sla_cap,
    build_sla_contact_tips_mesh,
    build_sla_laser_beam_mesh,
    build_sla_vat_frame_mesh,
    build_sla_msla_lcd_mesh,
    build_sla_msla_platform_mesh,
    build_sla_laser_tank_mesh,
    build_sla_laser_platform_mesh,
    build_oriented_sla_drain_holes_mesh,
    push_xz_strip_dual,
    build_sla_laser_hatch_mesh,
    build_sla_galvo_head_only_mesh,
    build_sla_recoater_blade_mesh,
    build_sla_suction_rings_mesh,
};

#[path="bead_view.rs"]
mod bead_view;
use bead_view::{BeadScene, DrawLayer};
#[path="wall_view.rs"]
mod wall_view;
#[path="section_view.rs"]
mod section_view;
#[path="zoom_view.rs"]
mod zoom_view;
#[path="view_cube.rs"]
mod view_cube;
#[path="trace_view.rs"]
mod trace_view;
use solid_moldflow::mechanics::Case;
#[path="fill_view.rs"]
mod fill_view;
use crate::state::{FillPreview,FillField};
use crate::model::{
    AssemblyGraph, BeadColorMode, BeadsFile, CncStageState, ColorCodeMode,
    FdmLayerVisibility, FeaAssemblySummary, MoldComputedMetrics,
    MoldStageState, MoldSubMode, MoldVariant, PartNode, PeelViewMode,
    SectionAxis, SlaPrinterArch, SlaStageState, SlaSubMode, SlaVariant,
    SlsStageState, WarpageDisplayMode,
};
use crate::sla_slicer::{SlaLaserMove, SlaSliceStack};
use crate::v3_engine::{DatumLockState, PhysicalFitState, WallSizingResult};
use makepad_widgets::makepad_draw::DrawVector;
use makepad_widgets::*;
use std::path::Path;

mod shaders;
pub use shaders::script_mod;
mod input;
mod overlay;
use overlay::*;
mod projection;
use projection::*;
mod powder;
use powder::*;

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawV2Solid {
    #[deref]
    draw_vars: DrawVars,
    #[live]
    model: Mat4f,
    #[live]
    u_color: Vec4f,
    #[live]
    u_flags: Vec4f,
    #[live]
    u_cut: Vec4f,
    #[live]
    u_extra: Vec4f,
}

impl DrawV2Solid {
    fn draw(&mut self, cx: &mut CxDraw, mesh: &Geometry) {
        self.draw_vars.geometry_id = Some(mesh.geometry_id());
        if self.draw_vars.can_instance() {
            let new_area = cx.add_instance(&mut self.draw_vars);
            self.draw_vars.area = cx.update_area_refs(self.draw_vars.area, new_area);
        }
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawV2Ghost {
    #[deref]
    draw_vars: DrawVars,
    #[live]
    model: Mat4f,
    #[live]
    u_clip: Vec4f,
    #[live]
    u_tint: Vec4f,
    #[live]
    u_region: Vec4f,
}

impl DrawV2Ghost {
    fn draw(&mut self, cx: &mut CxDraw, mesh: &Geometry) {
        self.draw_vars.geometry_id = Some(mesh.geometry_id());
        if self.draw_vars.can_instance() {
            let new_area = cx.add_instance(&mut self.draw_vars);
            self.draw_vars.area = cx.update_area_refs(self.draw_vars.area, new_area);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub enum Viewport3DAction {
    SubsystemBox(Vec<String>),
    #[default]
    None,
    CameraView(crate::model::CameraView),
    CameraChanged {
        yaw: f32,
        pitch: f32,
        distance: f32,
        pan_x: f32,
        pan_y: f32,
    },
    PartClicked {
        part_id: String,
        double_click: bool,
        surface_mm: Option<[f32;3]>,
    },
    BeadLayerChanged {
        layer: u32,
    },
    SlaLayerChanged {
        t: f32,
    },
    MotionFrame(f32),
    SnapFrame(f32),
    WallPicked{part:String,hit:Option<(usize,[f32;3])>},
    GateMoved{key:String,gate:usize,hit:Option<(usize,[f32;3])>,finished:bool},
    SpatialPinDropped {
        part_id: String,
        world_pos: [f32; 3],
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SceneMode {
    #[default]
    Assembly3D,
    FabBeads3D,
    Mold3D,
    Cnc3D,
    Sla3D,
    Sls3D,
    WallSizing3D,
    DatumLock3D,
    PhysicalFit3D,
    AdaptUnit3D,
}

struct UnitGroupPart {
    part_id: String,
    display_name: String,
    geom: Geometry,
    plate_offset: [f32; 3],
    top_y: f32,
    bbox_min: [f32; 3],
    bbox_max: [f32; 3],
    tris_local: Vec<[[f32; 3]; 3]>,
    color_rgba: [f32; 4],
}

struct GpuPartMesh {
    part_id: String,
    display_name: String,
    unit_id: String,
    geom: Geometry,
    tris_world: Vec<[[f32; 3]; 3]>,
    flex:Option<snap_view::Flex>,
    finish:Option<fit_view::Finish>,
    bbox_min: [f32; 3],
    bbox_max: [f32; 3],
    centroid_world: [f32; 3],
    peel_vec_world: [f32; 3],
    current_offset: [f32; 3],
    target_offset: [f32; 3],
    color_rgba: [f32; 4],
    is_outer_cover: bool,
    is_tiny_hardware: bool,
    peeled: bool,
    unit_locked: bool,
    fea_stress_ratio: f32,
    fea_fos: f32,
    fea_sigma_mpa: f32,
}

#[derive(Clone, Copy, Debug)]
struct OrbitCam {
    yaw: f32,
    pitch: f32,
    distance: f32,
    pan_x: f32,
    pan_y: f32,
}

impl Default for OrbitCam {
    fn default() -> Self {
        Self {
            yaw: -0.58,
            pitch: 0.38,
            distance: 6.35,
            pan_x: 0.0,
            pan_y: 0.05,
        }
    }
}

impl OrbitCam {
    fn target(&self) -> Vec3f {
        vec3(self.pan_x, self.pan_y, 0.0)
    }

    fn position(&self) -> Vec3f {
        let t = self.target();
        vec3(
            t.x + self.distance * self.pitch.cos() * self.yaw.sin(),
            t.y + self.distance * self.pitch.sin(),
            t.z + self.distance * self.pitch.cos() * self.yaw.cos(),
        )
    }

    fn view(&self) -> Mat4f {
        Mat4f::look_at(self.position(), self.target(), vec3(0.0, 1.0, 0.0))
    }

    fn projection(&self, aspect: f32) -> Mat4f {
        Mat4f::perspective(36.0, aspect.max(0.2), 0.05, 80.0)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SlaLiveReadout {
    pub active_area_cm2: f32,
    pub peak_area_cm2: f32,
    pub peel_force_n: f32,
    pub support_count: u32,
    pub active_move: usize,
    pub total_moves: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum DragMode {
    SubBox,
    #[default]
    None,
    Orbit,
    Pan,
    LayerScrub,
    MotionTrack,
    Snap([f32;3],bool),
    Joint([f32;3]),
    Gate(usize),
    Cube(crate::model::CameraView),
}

#[derive(Script, Widget)]
pub struct SolidViewport3D {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[rust]
    area: Area,
    #[live]
    draw_solid: DrawV2Solid,
    #[live]
    draw_ghost: DrawV2Ghost,
    #[live]
    draw_image: DrawQuad,
    #[redraw]
    #[live]
    draw_vec: DrawVector,
    #[redraw]
    #[live]
    draw_text: DrawText,
    #[new]
    pass: DrawPass,
    #[new]
    draw_list: DrawList,
    #[new]
    color_texture: Texture,
    #[new]
    depth_texture: Texture,
    #[rust]
    cam: OrbitCam,
    #[rust]
    zoom:zoom_view::Zoom,
    #[rust]
    pub cap_preview: Option<(String, Vec<solid_geometry::Triangle>)>,
    #[rust]
    drag_mode: DragMode,
    #[rust]
    down_pos: Vec2d,
    #[rust]
    down_tap_count: u32,
    #[rust]
    last_pos: Vec2d,
    #[rust]
    last_rect: Rect,
    #[rust]
    last_click_time: f64,
    #[rust]
    last_click_pos: Vec2d,
    #[rust]
    last_click_part: String,
    #[rust]
    scrubber_rect: Rect,
    // ---- Shared Scene State ----
    #[rust]
    scene_mode: SceneMode,
    #[rust]
    loaded_assembly_sig: String,
    #[rust]
    gpu_parts: Vec<GpuPartMesh>,
    #[rust]
    selected_part_id: String,
    #[rust]
    pub subsystem_selection: Option<std::collections::BTreeSet<String>>,
    #[rust]
    view_mode: PeelViewMode,
    #[rust]
    color_mode: ColorCodeMode,
    #[rust]
    peel_factor: f32,
    #[rust]
    section: crate::model::Section,
    #[rust]
    section_cache: section_view::Cache,
    #[rust]
    assembly_projection: Option<bool>,
    #[rust]
    source_only: bool,
    #[rust]
    allocate_mode: bool,
    #[rust]
    top_pareto_callouts: Vec<(String, String, String, u32)>,
    #[rust]
    fea_summary: FeaAssemblySummary,
    #[rust]
    interference_parts: std::collections::BTreeSet<String>,
    #[rust]
    part_kinematic_mats: std::collections::HashMap<String, Mat4f>,
    #[rust]
    kinematic_badge: Option<(String, String)>,
    #[rust]
    ruler_3d: crate::state::phase8::Ruler3dOverlay,
    #[rust]
    pose_fea_badge: Option<(String, String)>,
    #[rust]
    hardware_stream_badge: Option<(String, String)>,
    #[rust]
    comparison:crate::state::TraceView,
    // ---- Shared Floor & Active Part Geometry (for Mold / CNC / SLA / Preview) ----
    #[rust]
    pei_bed_geom: Option<Geometry>,
    #[rust]
    nozzle_geom: Option<Geometry>,
    #[rust]
    bead_scene: BeadScene,
    #[rust]
    active_part_geom: Option<Geometry>,
    #[rust]
    active_part_sig: String,
    #[rust]
    active_part_raw_verts: Vec<f32>,
    #[rust]
    active_part_raw_indices: Vec<u32>,
    #[rust]
    active_part_tris: Vec<[[f32; 3]; 3]>,
    #[rust]
    active_part_mm_per_unit: f32,
    #[rust]
    active_origin_mm: [f32;3],
    #[rust]
    has_cooling_solution: bool,
    #[rust]
    active_part_half: [f32; 3],
    #[rust]
    active_part_height: f32,
    #[rust]
    active_part_color: [f32; 4],
    #[rust]
    active_part_name: String,
    #[rust]
    slicing_in_progress: bool,
    #[rust]
    beads_data: Option<BeadsFile>,
    #[rust]
    beads_sig: String,
    #[rust]
    bay_report: Option<String>,
    #[rust]
    preview_overlay: Option<(String, String, u32)>,
    #[rust]
    active_layer: u32,
    #[rust]
    active_move: u32,
    #[rust]
    bead_color_mode: BeadColorMode,
    #[rust]
    fdm_layers: FdmLayerVisibility,
    #[rust]
    infill_label: String,
    #[rust]
    beads_dirty: bool,
    #[rust]
    has_overhang_supports: bool,
    // ---- ADR-17 Mold3D Procedural Geometries & State ----
    #[rust]
    mold_state: MoldStageState,
    #[rust]
    mold_geom_sig: String,
    #[rust]
    flow_preview:Option<std::sync::Arc<FillPreview>>,
    #[rust]
    flow_geom:Option<Geometry>,
    #[rust]
    flow_field:FillField,
    #[rust]
    recording: Option<fill_view::Recording>,
    #[rust]
    mold_cavity_geom: Option<Geometry>,
    #[rust]
    mold_sprue_geom: Option<Geometry>,
    #[rust]
    mold_core_geom: Option<Geometry>,
    #[rust]
    mold_pillars_geom: Option<Geometry>,
    #[rust]
    mold_ejectors_geom: Option<Geometry>,
    #[rust]
    mold_slider_pos_geom: Option<Geometry>,
    #[rust]
    mold_slider_neg_geom: Option<Geometry>,
    #[rust]
    mold_review_label: String,
    #[rust]
    original_mold_geom: Option<Geometry>,
    // ---- ADR-19 / LD-19 v2.2 Cooling, 5x Warpage & BVH Ejector Stress ----
    #[rust]
    mold_cooling_geom: Option<Geometry>,
    #[rust]
    mold_warped_part_geom: Option<Geometry>,
    #[rust]
    mold_bvh_pins_geom: Option<Geometry>,
    #[rust]
    mold_pin_rings_geom: Option<Geometry>,
    #[rust]
    mold_housing_geom: Option<Geometry>,
    #[rust]
    mold_cooling_sig: String,
    #[rust]
    mold_warp_sig: String,
    #[rust]
    mold_bvh_sig: String,
    #[rust]
    mold_metrics_cache: MoldComputedMetrics,
    #[rust]
    mold_parting_segments: Vec<[[f32; 3]; 2]>,
    #[rust]
    mold_parting_step_mm: f32,
    #[rust]
    mold_cool_anchor_world: [f32; 3],
    #[rust]
    mold_warp_anchor_world: [f32; 3],
    #[rust]
    mold_pin_anchor_world: [f32; 3],
    // ---- ADR-17 5-Axis Trunnion CNC3D Procedural Geometries & State ----
    #[rust]
    cnc_state: CncStageState,
    #[rust]
    cnc_geom_sig: String,
    #[rust]
    cnc_a_deg: f32,
    #[rust]
    cnc_c_deg: f32,
    #[rust]
    cnc_base_yoke_geom: Option<Geometry>,
    #[rust]
    cnc_cradle_geom: Option<Geometry>,
    #[rust]
    cnc_platter_vise_geom: Option<Geometry>,
    #[rust]
    cnc_billet_ghost_geom: Option<Geometry>,
    #[rust]
    cnc_toolpath_geom: Option<Geometry>,
    #[rust]
    cnc_spindle_geom: Option<Geometry>,
    // ---- ADR-17 True Dual-Mode Layer-by-Layer SLA3D Procedural Geometries & State ----
    #[rust]
    sla_state: SlaStageState,
    #[rust]
    sla_geom_sig: String,
    #[rust]
    sla_tilt_deg: f32,
    #[rust]
    sla_support_count: u32,
    #[rust]
    sla_total_layers: u32,
    #[rust]
    sla_layer_mm: f32,
    #[rust]
    sla_vat_frame_geom: Option<Geometry>,
    #[rust]
    sla_vat_liquid_geom: Option<Geometry>,
    #[rust]
    sla_platform_geom: Option<Geometry>,
    #[rust]
    sla_supports_geom: Option<Geometry>,
    #[rust]
    sla_drains_geom: Option<Geometry>,
    #[rust]
    sla_uv_slice_geom: Option<Geometry>,
    #[rust]
    sla_uv_rays_geom: Option<Geometry>,
    #[rust]
    sla_galvo_recoater_geom: Option<Geometry>,
    #[rust]
    sla_contact_tips_geom: Option<Geometry>,
    #[rust]
    sla_drain_anchor_local: [f32; 3],
    #[rust]
    sla_tip_anchor_local: [f32; 3],
    #[rust]
    sla_support_tips_local: Vec<[f32; 3]>,
    #[rust]
    sla_rot_y_bounds: [f32; 2],
    #[rust]
    sla_h_total: f32,
    #[rust]
    sla_part_dy_local: f32,
    #[rust]
    sla_active_area_cm2: f32,
    #[rust]
    sla_peak_area_cm2: f32,
    #[rust]
    sla_peel_force_n: f32,
    #[rust]
    sla_laser_hit_world: [f32; 3],
    // ---- v2.6 True Stacked Layer-Tile SLA Geometries & Live Micro-Cycle ----
    #[rust]
    sla_cured_tiles_geom: Option<Geometry>,
    #[rust]
    sla_uv_tiles_geom: Option<Geometry>,
    #[rust]
    sla_recoater_blade_geom: Option<Geometry>,
    #[rust]
    sla_suction_rings_geom: Option<Geometry>,
    #[rust]
    sla_has_real_stack: bool,
    #[rust]
    sla_has_suction_rings: bool,
    #[rust]
    sla_vat_x: f32,
    #[rust]
    sla_peel_lift: f32,
    #[rust]
    sla_uv_flash: f32,
    #[rust]
    sla_wiper_x: f32,
    #[rust]
    sla_active_slab: usize,
    #[rust]
    sla_total_slabs: usize,
    #[rust]
    sla_active_move: usize,
    #[rust]
    sla_total_moves: usize,
    #[rust]
    sla_active_h: f32,
    #[rust]
    sla_tile_sig: String,
    #[rust]
    sla_exact_moves_sig: String,
    #[rust]
    sla_exact_laser_moves: Vec<SlaLaserMove>,
    #[rust]
    sla_part_local_mat: Mat4f,
    #[rust]
    sla_cut_y_local: f32,
    // ---- v2.4 Smooth Camera Focus & Adapt Indivisible-Unit Multi-Part Stage ----
    #[rust]
    cam_animating: bool,
    #[rust]
    pub prompt_link: Option<[f32;4]>,
    #[rust]
    cam_target: OrbitCam,
    #[rust]
    unit_group_sig: String,
    #[rust]
    unit_group_name: String,
    #[rust]
    unit_group_process_label: String,
    #[rust]
    unit_group_summary_line: String,
    #[rust]
    unit_group_cost_line: String,
    #[rust]
    unit_group_parts: Vec<UnitGroupPart>,
    // ---- v3.0 SLS3D / WallSizing3D / DatumLock3D / PhysicalFit3D ----
    #[rust]
    assembly_center_mm: [f32; 3],
    #[rust]
    assembly_scale: f32,
    #[rust]
    sls_state: SlsStageState,
    #[rust]
    sls_bed_geom: Option<Geometry>,
    #[rust]
    sls_laser_geom: Option<Geometry>,
    #[rust]
    sls_hit:bool,
    #[rust]
    sls_section_key:Option<(String,u32)>,
    #[rust]
    wall_sizing: WallSizingResult,
    #[rust]
    wall_geom_sig: String,
    #[rust]
    wall_mesh: Option<Geometry>,
    #[rust]
    wall_deformed: Option<Geometry>,
    #[rust]
    wall_picker:Option<bool>,
    #[rust]
    wall_case:Case,
    #[rust]
    datum_lock: DatumLockState,
    #[rust]
    datum_rings_geom: Option<Geometry>,
    #[rust]
    datum_rings_sig: String,
    #[rust]
    physical_fit: PhysicalFitState,
}

impl ScriptHook for SolidViewport3D {
    fn on_after_new(&mut self, vm: &mut ScriptVm) {
        vm.with_cx_mut(|cx| {
            self.color_texture = Texture::new_with_format(
                cx,
                TextureFormat::RenderBGRAu8 {
                    size: TextureSize::Auto,
                    initial: true,
                },
            );
            self.depth_texture = Texture::new_with_format(
                cx,
                TextureFormat::DepthD32 {
                    size: TextureSize::Auto,
                    initial: true,
                },
            );
            let bg = vec4(0.145, 0.149, 0.169, 1.0);
            self.pass.set_color_texture(
                cx,
                &self.color_texture,
                DrawPassClearColor::ClearWith(bg),
            );
            self.pass.set_depth_texture(
                cx,
                &self.depth_texture,
                DrawPassClearDepth::ClearWith(1.0),
            );
            self.pass.set_keep_camera_matrix(cx, true);

            let bed = Geometry::new(cx);
            let (bv, bi) = build_pei_bed_geometry();
            bed.update(cx, bi, bv);
            self.pei_bed_geom = Some(bed);

            let noz = Geometry::new(cx);
            let (nv, ni) = build_brass_nozzle_geometry();
            noz.update(cx, ni, nv);
            self.nozzle_geom = Some(noz);

            let spin = Geometry::new(cx);
            let (sv, si) = build_cnc_spindle_geometry(0.025, true);
            spin.update(cx, si, sv);
            self.cnc_spindle_geom = Some(spin);

            self.active_part_geom = Some(Geometry::new(cx));
            self.mold_cavity_geom = Some(Geometry::new(cx));
            self.mold_sprue_geom = Some(Geometry::new(cx));
            self.mold_core_geom = Some(Geometry::new(cx));
            self.mold_pillars_geom = Some(Geometry::new(cx));
            self.mold_ejectors_geom = Some(Geometry::new(cx));
            self.mold_slider_pos_geom = Some(Geometry::new(cx));
            self.mold_slider_neg_geom = Some(Geometry::new(cx));
            self.mold_cooling_geom = Some(Geometry::new(cx));
            self.mold_warped_part_geom = Some(Geometry::new(cx));
            self.mold_bvh_pins_geom = Some(Geometry::new(cx));
            self.mold_pin_rings_geom = Some(Geometry::new(cx));
            self.mold_housing_geom = Some(Geometry::new(cx));
            self.cnc_base_yoke_geom = Some(Geometry::new(cx));
            self.cnc_cradle_geom = Some(Geometry::new(cx));
            self.cnc_platter_vise_geom = Some(Geometry::new(cx));
            self.cnc_billet_ghost_geom = Some(Geometry::new(cx));
            self.cnc_toolpath_geom = Some(Geometry::new(cx));
            self.sla_vat_frame_geom = Some(Geometry::new(cx));
            self.sla_vat_liquid_geom = Some(Geometry::new(cx));
            self.sla_platform_geom = Some(Geometry::new(cx));
            self.sla_supports_geom = Some(Geometry::new(cx));
            self.sla_drains_geom = Some(Geometry::new(cx));
            self.sla_uv_slice_geom = Some(Geometry::new(cx));
            self.sla_uv_rays_geom = Some(Geometry::new(cx));
            self.sla_galvo_recoater_geom = Some(Geometry::new(cx));
            self.sla_contact_tips_geom = Some(Geometry::new(cx));
            self.sla_cured_tiles_geom = Some(Geometry::new(cx));
            self.sla_uv_tiles_geom = Some(Geometry::new(cx));
            self.sla_recoater_blade_geom = Some(Geometry::new(cx));
            self.sla_suction_rings_geom = Some(Geometry::new(cx));
            self.sls_bed_geom = Some(Geometry::new(cx));
            self.sls_laser_geom = Some(Geometry::new(cx));
            self.datum_rings_geom = Some(Geometry::new(cx));
            self.assembly_scale = 0.01;
            self.fdm_layers = FdmLayerVisibility::default();
            self.sla_vat_x = 1.65;

            self.active_part_color = [0.91, 0.52, 0.19, 1.0];
            self.active_part_half = [0.8, 0.5, 0.8];
            self.active_part_height = 1.0;
            self.active_part_mm_per_unit = 50.0;
            self.sla_total_layers = 800;
            self.sla_layer_mm = 0.05;
            self.sla_h_total = 1.4;
            self.cam = OrbitCam::default();
            self.active_layer = 1;
            self.active_move = 1;
            self.peel_factor = 0.45;
            self.section = Default::default();
        });
    }
}

impl SolidViewport3D {
    /// Ensure the active single part `.meshbin` is uploaded into `active_part_geom`, normalized
    /// cleanly to `max_span = 2.10` with base seated at `y = 0`, `pos.w = edge_sharpness` (for
    /// golden R2.5 fillet & CNC sharp internal corner highlights!), and `normal.w = y_frac`!
    fn ensure_active_part_uploaded(&mut self, cx: &mut Cx, part_meshbin_path: &str, name: &str) {
        self.active_part_name = name.to_string();
        let cnc=self.scene_mode==SceneMode::Cnc3D;
        let signature=if cnc {format!("cnc:{part_meshbin_path}")}else{part_meshbin_path.to_owned()};
        if self.active_part_sig == signature {
            return;
        }
        let Some(orig) = TriMesh::read_meshbin(Path::new(part_meshbin_path)) else {
            return;
        };
        let (olo, ohi) = orig.bbox();
        let ocx = 0.5 * (olo[0] + ohi[0]);
        let ocy = 0.5 * (olo[1] + ohi[1]);
        let oz0 = olo[2];
        let sx = (ohi[0] - olo[0]).max(1.0);
        let sy = (ohi[1] - olo[1]).max(1.0);
        let sz = (ohi[2] - olo[2]).max(0.5);
        let max_span = sx.max(sy).max(sz * 1.15).max(8.0);
        let s = 2.15 / max_span;

        let half_x = (sx * 0.5 * s).max(0.22);
        let half_z = (sy * 0.5 * s).max(0.22);
        let height_y = (sz * s).max(0.22);
        self.active_part_half = [half_x, height_y * 0.5, half_z];
        self.active_part_height = height_y;
        self.active_part_mm_per_unit = 1.0 / s.max(1e-5);
        self.active_origin_mm=[ocx,ocy,oz0];

        let mut verts = Vec::with_capacity(orig.positions.len() * 8);
        let mut norm_pts = Vec::with_capacity(orig.positions.len());
        let mut sharp=std::collections::HashSet::new();
        if cnc{
            let mesh=orig.indices.as_chunks::<3>().0.iter().map(|t|t.map(|j|orig.positions[j as usize])).collect::<Vec<_>>();
            if let Ok(report)=solid_geometry::dfm::corners(&mesh){
                for p in report.sharp.iter().flatten(){sharp.insert(p.map(f32::to_bits));}
            }
        }
        for (i, &p) in orig.positions.iter().enumerate() {
            let wx = (p[0] - ocx) * s;
            let wy = (p[2] - oz0) * s;
            let wz = -(p[1] - ocy) * s;
            norm_pts.push([wx, wy, wz]);
            let n = orig.normals.get(i).copied().unwrap_or([0.0, 0.0, 1.0]);
            let wn = [n[0], n[2], -n[1]];
            let y_frac = (wy / height_y).clamp(0.0, 1.0);
            let edge_sharp=if sharp.contains(&p.map(f32::to_bits)){1.}else{0.};
            verts.extend_from_slice(&[wx, wy, wz, edge_sharp, wn[0], wn[1], wn[2], y_frac]);
        }

        // Cache normalized triangles (<= 12,000 tris) for <1 ms real-time SLA plane slicing & mesh-anchored supports
        let n_tris = orig.indices.len() / 3;
        let step = (n_tris / 12_000).max(1);
        let mut cached_tris = Vec::with_capacity((n_tris / step) + 1);
        let mut ti = 0usize;
        while ti < n_tris {
            let i0 = orig.indices[ti * 3] as usize;
            let i1 = orig.indices[ti * 3 + 1] as usize;
            let i2 = orig.indices[ti * 3 + 2] as usize;
            if i0 < norm_pts.len() && i1 < norm_pts.len() && i2 < norm_pts.len() {
                cached_tris.push([norm_pts[i0], norm_pts[i1], norm_pts[i2]]);
            }
            ti += step;
        }
        self.active_part_tris = cached_tris;
        self.active_part_raw_verts = verts.clone();
        self.active_part_raw_indices = orig.indices.clone();

        if let Some(g) = &self.active_part_geom {
            g.update(cx, orig.indices, verts);
        }
        self.active_part_sig=signature;
    }

    fn draw_scene(&mut self, cx: &mut Cx2d) {
        if let Some(recording)=&self.recording {
            let phase=recording.phase;
            self.draw_fill(cx,phase);
            return;
        }
        match self.scene_mode {
            SceneMode::Assembly3D => self.draw_assembly_scene(cx),
            SceneMode::FabBeads3D => self.draw_fab_beads_scene(cx),
            SceneMode::Mold3D => self.draw_mold_scene(cx),
            SceneMode::Cnc3D => self.draw_cnc_scene(cx),
            SceneMode::Sla3D => self.draw_sla_scene(cx),
            SceneMode::Sls3D => self.draw_sls_scene(cx),
            SceneMode::WallSizing3D => self.draw_wall_sizing_scene(cx),
            SceneMode::DatumLock3D => self.draw_datum_lock_scene(cx),
            SceneMode::PhysicalFit3D => self.draw_physical_fit_scene(cx),
            SceneMode::AdaptUnit3D => self.draw_adapt_unit_scene(cx),
        }
    }

    fn draw_2d_overlay(&mut self, cx: &mut Cx2d, rect: Rect, view: &Mat4f, proj: &Mat4f) {
        match self.scene_mode {
            SceneMode::Assembly3D => {
                self.draw_assembly_overlay(cx,rect,view,proj);
                self.comparison_overlay(cx,rect,view,proj);
            }
            SceneMode::FabBeads3D => self.draw_beads_overlay(cx, rect, view, proj),
            SceneMode::Mold3D => self.draw_mold_overlay(cx, rect, view, proj),
            SceneMode::Cnc3D => self.draw_cnc_overlay(cx, rect, view, proj),
            SceneMode::Sla3D => self.draw_sla_overlay(cx, rect, view, proj),
            SceneMode::Sls3D => self.draw_sls_overlay(cx, rect, view, proj),
            SceneMode::WallSizing3D => self.draw_wall_sizing_overlay(cx, rect, view, proj),
            SceneMode::DatumLock3D => self.draw_datum_lock_overlay(cx, rect, view, proj),
            SceneMode::PhysicalFit3D => self.draw_physical_fit_overlay(cx, rect, view, proj),
            SceneMode::AdaptUnit3D => self.draw_adapt_unit_overlay(cx, rect, view, proj),
        }
    }

    fn flush_labels(&mut self, cx: &mut Cx2d, labels: Vec<(f32, f32, String, u32, f32)>) {
        for (lx, ly, txt, hex, sz) in labels {
            self.draw_text.text_style.font_size = sz;
            self.draw_text.color = rgba(hex, 1.0);
            self.draw_text.draw_abs(cx, dvec2(lx as f64, ly as f64), &txt);
        }
    }

}

fn build_datum_rings_mesh(
    datums: &[crate::v3_engine::DetectedDatum],
    ab_center: [f32; 3],
    ab_scale: f32,
) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    for dt in datums.iter().take(4) {
        let wp = [
            (dt.world_center_mm[0] - ab_center[0]) * ab_scale,
            (dt.world_center_mm[2] - ab_center[2]) * ab_scale,
            -(dt.world_center_mm[1] - ab_center[1]) * ab_scale,
        ];
        let r = (dt.radius_mm * ab_scale).clamp(0.11, 0.42);
        let segs = 24usize;
        for s in 0..segs {
            let a0 = s as f32 * std::f32::consts::TAU / segs as f32;
            let a1 = (s + 1) as f32 * std::f32::consts::TAU / segs as f32;
            let p0 = [wp[0] + r * a0.cos(), wp[1] + 0.02, wp[2] + r * a0.sin()];
            let p1 = [wp[0] + r * a1.cos(), wp[1] + 0.02, wp[2] + r * a1.sin()];
            let lo = [
                p0[0].min(p1[0]) - 0.018,
                p0[1] - 0.018,
                p0[2].min(p1[2]) - 0.018,
            ];
            let hi = [
                p0[0].max(p1[0]) + 0.018,
                p0[1] + 0.018,
                p0[2].max(p1[2]) + 0.018,
            ];
            push_box_tagged(&mut v, &mut i, lo, hi, 0.0);
        }
    }
    (v, i)
}

fn rgba(hex: u32, alpha: f32) -> Vec4f {
    vec4(
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
        alpha,
    )
}

#[cfg(test)]
mod tests;

// =========================================================================
// ADR-19 / LD-19 Pure-Rust AABB-BVH Dual-Raycast Undercut & Cooling/Warpage
// =========================================================================

#[derive(Clone, Debug, Default)]
pub struct BvhEjectorPin {
    pub pos_world: [f32; 3],
    pub stress_mpa: f32,
    pub whitening_risk: bool,
}

#[path="cooling_view.rs"]
mod cooling_view;
use cooling_view::*;

struct EjectorPinsMeshPack {
    pin_verts: Vec<f32>,
    pin_indices: Vec<u32>,
    ring_verts: Vec<f32>,
    ring_indices: Vec<u32>,
    anchor: [f32; 3],
}

/// Build BVH-anchored underside chrome ejector pins + glowing green/coral stress-whitening alert rings!
fn build_bvh_ejector_pins_and_rings(
    pins: &[BvhEjectorPin],
    base_y: f32,
    pin_dia_mm: f32,
    mm_per_unit: f32,
) -> EjectorPinsMeshPack {
    let mut pv = Vec::new();
    let mut pi = Vec::new();
    let mut rv = Vec::new();
    let mut ri = Vec::new();

    let r_pin = (pin_dia_mm * 0.5) / mm_per_unit.max(1e-5);
    let mut anchor = [0.0, 0.0, 0.0];
    let mut best_score = -1.0f32;

    for pin in pins {
        let p = pin.pos_world;
        push_cylinder_y(&mut pv, &mut pi, p[0], p[2], base_y, p[1], r_pin, r_pin, 12, 2.0);
        // Ejector base flange collar on lower plate
        push_cylinder_y(&mut pv, &mut pi, p[0], p[2], base_y, base_y + 0.045, r_pin * 1.5, r_pin * 1.5, 12, 1.0);

        // Glowing contact pad ring: coral/amber alert (tag 6.0) when whitening risk, cyan-emerald (tag 5.0) when safe!
        let ring_r = r_pin * 2.15;
        let ring_tag = if pin.whitening_risk { 6.0 } else { 5.0 };
        let sides = 16usize;
        for k in 0..sides {
            let a0 = k as f32 * std::f32::consts::TAU / sides as f32;
            let a1 = (k + 1) as f32 * std::f32::consts::TAU / sides as f32;
            let q0 = [p[0] + a0.cos() * ring_r, p[1] - 0.008, p[2] + a0.sin() * ring_r];
            let q1 = [p[0] + a1.cos() * ring_r, p[1] - 0.008, p[2] + a1.sin() * ring_r];
            push_oval_bead_tube(&mut rv, &mut ri, q0, q1, 0.018, 0.018, ring_tag, 0.0);
        }

        let score = if pin.whitening_risk { 1e6 } else { 0.0 } + pin.stress_mpa;
        if score > best_score {
            best_score = score;
            anchor = p;
        }
    }

    EjectorPinsMeshPack {
        pin_verts: pv,
        pin_indices: pi,
        ring_verts: rv,
        ring_indices: ri,
        anchor,
    }
}
