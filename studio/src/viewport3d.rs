//! Native Makepad Metal 3D Viewport (`SolidViewport3D`) for `solid-studio` v2.1 (`ADR-16..18`).
//!
//! Zero hardcoded models or static PNG stand-ins. Five hardware-Z-buffered real-time Metal 3D modes:
//! 1. **Assembly3D (`LD-16` / `LD-18`)**: Multi-part CAD assembly with 60fps Click-to-Peel,
//!    5-color Process / 3-color Progress / Material / Cost Heatmap shading, `Full`/`Peel`/`Interior`/
//!    `Section` cutaway with glowing amber rim, and exact ray-triangle picking down to smallest washer.
//! 2. **FabBeads3D (`LD-16B`)**: Real `Makepad Fab` `SBD1` smooth-shaded 6-sided 3D extruded filament
//!    tubes, Gyroid infill, violet supports, 3D brass nozzle, frosted upper ghost & vertical layer rail.
//! 3. **Mold3D (`LD-17` / `LD-17A`)**: Real normal-based Draft-Angle Heatmap + glowing cyan parting
//!    line + animated Upper Cavity / Lower Core / 4 Guide Pillars / 8 Ejector Pins / 2 Violet Side
//!    Sliders + **Mold DFM Morph** (live `+1.5°` taper, golden `R2.5` fillet highlights, pass-through
//!    undercut removal & translucent Violet Original Design Ghost) + **Moldflow** fill wave!
//! 4. **Cnc3D (`LD-17B`)**: Real procedural **5-Axis A/C Dual-Axis Trunnion Cradle** rotating the
//!    loaded part live inside a translucent 6061 aluminum billet ghost, with glowing cyan curved
//!    5-axis toolpaths, HSK-63A spindle + golden φ6 ball-nose cutter, cobalt coolant jet & sharp
//!    internal corner alert!
//! 5. **Sla3D (`LD-17C`)**: Real part rotated to `35°`/`45°`/`0°` suspended upside-down from an
//!    animated brushed-silver inverted build platform rising out of a glowing translucent amethyst
//!    liquid resin vat, with fine-needle violet tree supports, 2 cyan `Ø4 mm` drain holes & hollow cut!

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

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw
    use mod.geom

    // Pass 1: Unified Multi-Stage Opaque Metal Studio PBR Shader:
    //   u_flags.x == 0.0 -> Assembly3D / Solid Part PBR (section cut + selection rim)
    //   u_flags.x == 1.0 -> Dark Textured Grid Floor / PEI Build Plate
    //   u_flags.x == 2.0 -> Real 3D Extruded Filament Beads (pos.w = role, normal.w = speed/flow)
    //   u_flags.x == 3.0 -> Machined Metal Tooling (pos.w: 0=brass/gold, 1=dark anodized, 2=chrome, 3=cobalt ring, 4=violet slider/ring, 5=cyan highlight, 6=coral alert)
    //   u_flags.x == 4.0 -> Injection Mold Part (u_flags.z: 0=Demold Draft Heatmap, 1=DFM Morph +1.5°/R2.5, 2=Moldflow Wave; pos.w=edge_sharpness, normal.w=y_frac)
    //   u_flags.x == 5.0 -> CNC 6061 Machined Part (pos.w=sharp_inner_corner_flag, u_flags.z=show_sharp_alert)
    //   u_flags.x == 6.0 -> SLA Amethyst Tough Photopolymer Part (optional hollow section cut via u_cut)
    mod.draw.DrawV2Solid = mod.std.set_type_default() do #(DrawV2Solid::script_shader(vm)){
        alpha_blend: false
        cull_mode: @None

        vertex_pos: vertex_position(vec4f)
        fb0: fragment_output(0, vec4f)
        draw_call: uniform_buffer(draw.DrawCallUniforms)
        draw_pass: uniform_buffer(draw.DrawPassUniforms)
        draw_list: uniform_buffer(draw.DrawListUniforms)
        geom: vertex_buffer(geom.IcoVertex, geom.IcoGeom)

        v_world: varying(vec3f)
        v_local: varying(vec3f)
        v_normal: varying(vec3f)
        v_ch_a: varying(float)
        v_ch_b: varying(float)

        vertex: fn() {
            let p_in = vec3(self.geom.pos.x, self.geom.pos.y, self.geom.pos.z)
            let kind = self.u_flags.x
            let p = vec4(p_in.x, p_in.y, p_in.z, 1.0)
            let n = vec4(self.geom.normal.x, self.geom.normal.y, self.geom.normal.z, 0.0)
            let world = self.model * p
            self.v_local = p.xyz
            self.v_world = world.xyz
            self.v_normal = (self.model * n).xyz
            self.v_ch_a = self.geom.pos.w
            self.v_ch_b = self.geom.normal.w
            let view_pos = self.draw_pass.camera_view * world
            self.vertex_pos = self.draw_pass.camera_projection * view_pos
        }

        heat_ramp: fn(t: float) -> vec3f {
            let c0 = vec3(0.18, 0.56, 0.90)
            let c1 = vec3(0.24, 0.80, 0.62)
            let c2 = vec3(0.95, 0.72, 0.24)
            let c3 = vec3(0.92, 0.28, 0.24)
            let a = mix(c0, c1, clamp(t * 3.0, 0.0, 1.0))
            let b = mix(a, c2, clamp((t - 0.33) * 3.0, 0.0, 1.0))
            return mix(b, c3, clamp((t - 0.66) * 3.0, 0.0, 1.0))
        }

        pixel: fn() {
            let kind = self.u_flags.x
            let selected = self.u_flags.y
            let submode = self.u_flags.z

            // Optional X/Y/Z live section cut for Assembly3D & SLA Hollow Section
            // u_cut.w > 0.5 inverts clip (discards coord > cut_pos, keeping coord <= cut_pos e.g. z <= 0.0!)
            let axis = self.u_cut.x
            let cut_pos = self.u_cut.y
            let cut_on = self.u_cut.z
            let cut_inv = self.u_cut.w
            let coord = mix(
                mix(self.v_world.x, self.v_world.z, step(0.5, axis)),
                self.v_world.y,
                step(1.5, axis)
            )
            let d_cut = coord - cut_pos
            if (kind < 0.5 || kind > 5.5 || (kind > 2.5 && kind < 3.5)) && cut_on > 0.5 {
                if cut_inv > 0.5 && d_cut > 0.0 {
                    discard()
                }
                if cut_inv <= 0.5 && d_cut < 0.0 {
                    discard()
                }
            }

            let cam_world = self.draw_pass.camera_inv * vec4(0.0, 0.0, 0.0, 1.0)
            let cam_pos = cam_world.xyz / max(cam_world.w, 0.00001)
            let view_dir = normalize(cam_pos - self.v_world)
            let n_raw = normalize(self.v_normal)
            let facing = dot(n_raw, view_dir)
            let side_sign = step(0.0, facing) * 2.0 - 1.0
            let n = n_raw * side_sign

            let key_dir = normalize(vec3(-0.36, 0.82, 0.46))
            let fill_dir = normalize(vec3(0.70, 0.34, -0.62))
            let back_dir = normalize(vec3(0.18, -0.40, -0.90))
            let key = max(dot(n, key_dir), 0.0)
            let fill = max(dot(n, fill_dir), 0.0)
            let back_l = max(dot(n, back_dir), 0.0)
            let half_v = normalize(key_dir + view_dir)
            let spec = pow(max(dot(n, half_v), 0.0), 42.0)
            let fres = pow(clamp(1.0 - max(dot(n, view_dir), 0.0), 0.0, 1.0), 2.3)

            // ---- Mode 1: Dark Textured PEI / Studio Floor Grid ----
            if kind > 0.5 && kind < 1.5 {
                let wx = self.v_world.x
                let wz = self.v_world.z
                let grain = fract(sin(wx * 87.3 + wz * 131.9) * 43758.5453) * 0.016
                let base = vec3(0.102, 0.106, 0.122) + vec3(grain, grain, grain)
                let gx = abs(fract(wx * 2.4 + 0.5) - 0.5)
                let gz = abs(fract(wz * 2.4 + 0.5) - 0.5)
                let gline = max(1.0 - smoothstep(0.008, 0.022, gx), 1.0 - smoothstep(0.008, 0.022, gz))
                let bed = mix(base, vec3(0.19, 0.21, 0.25), gline * 0.62)
                let edge_d = max(abs(wx), abs(wz))
                let border = smoothstep(2.04, 2.07, edge_d) * (1.0 - smoothstep(2.08, 2.11, edge_d))
                let bed_b = mix(bed, vec3(0.42, 0.37, 0.26), border * 0.55)
                let lit = bed_b * (0.48 + key * 0.48 + fill * 0.16)
                return vec4(lit, 1.0)
            }

            // ---- Mode 2: Real 3D Extruded Filament Beads ----
            if kind > 1.5 && kind < 2.5 {
                let r = self.v_ch_a
                let c_outer = vec3(0.937, 0.510, 0.169)
                let c_inner = vec3(0.941, 0.722, 0.251)
                let c_infill = vec3(0.196, 0.741, 0.847)
                let c_supp = vec3(0.608, 0.447, 0.933)
                let c_travel = vec3(0.400, 0.741, 1.000)
                let c_top = vec3(0.902, 0.608, 0.220)
                let c_tip = vec3(0.314, 0.845, 0.545)

                let rc1 = mix(c_outer, c_inner, step(0.5, r))
                let rc2 = mix(rc1, c_infill, step(1.5, r))
                let rc3 = mix(rc2, c_supp, step(2.5, r))
                let rc4 = mix(rc3, c_travel, step(3.5, r))
                let rc5 = mix(rc4, c_top, step(4.5, r))
                let role_col = mix(rc5, c_tip, step(6.5, r))

                let ramp_col = self.heat_ramp(clamp(self.v_ch_b, 0.0, 1.0))
                let is_tip = step(6.5, r)
                let is_travel = step(3.5, r) * (1.0 - step(4.5, r))
                let base_col = mix(role_col, mix(ramp_col, c_travel, is_travel), step(0.5, submode))
                let albedo = mix(base_col, c_tip, is_tip)

                let diff = key * 0.64 + fill * 0.26 + back_l * 0.14
                let glossy = pow(max(dot(n, half_v), 0.0), 32.0)
                let lit = albedo * (0.30 + diff) + vec3(1.0, 0.97, 0.92) * (glossy * 0.30) + vec3(0.28, 0.90, 0.56) * (is_tip * 0.26)
                return vec4(lit, 1.0)
            }

            // ---- Mode 3: Machined Tooling / Mold Hardware / 5-Axis Trunnion / SLA Rig & Supports ----
            // Supports optional world-Y curing clip via u_extra.x (1.0=MSLA keep y>=y_cure, -1.0=Laser keep y<=y_surf)
            if kind > 2.5 && kind < 3.5 {
                let cure_mode = self.u_extra.x
                let cure_y = self.u_extra.y
                if cure_mode > 0.5 && self.v_world.y < cure_y {
                    discard()
                }
                if cure_mode < -0.5 && self.v_world.y > cure_y {
                    discard()
                }

                let tag = self.v_ch_a
                let c_brass = vec3(0.88, 0.70, 0.28)
                let c_dark = vec3(0.24, 0.27, 0.33)
                let c_chrome = vec3(0.76, 0.80, 0.86)
                let c_cobalt = vec3(0.30, 0.62, 1.00)
                let c_violet = vec3(0.72, 0.48, 0.96)
                let c_cyan = vec3(0.25, 0.86, 0.96)
                let c_coral = vec3(0.96, 0.36, 0.34)
                let c_uv_bright = vec3(0.56, 0.92, 1.00)
                let c_laser = vec3(0.88, 0.78, 1.00)

                let m1 = mix(c_brass, c_dark, step(0.5, tag))
                let m2 = mix(m1, c_chrome, step(1.5, tag))
                let m3 = mix(m2, c_cobalt, step(2.5, tag))
                let m4 = mix(m3, c_violet, step(3.5, tag))
                let m5 = mix(m4, c_cyan, step(4.5, tag))
                let m6 = mix(m5, c_coral, step(5.5, tag))
                let m7 = mix(m6, c_uv_bright, step(6.5, tag))
                let albedo = mix(m7, c_laser, step(7.5, tag))

                let is_emissive = step(6.5, tag)
                let glow_tag = step(2.5, tag)
                let metal_spec = pow(max(dot(n, half_v), 0.0), 58.0)
                let lit_std = albedo * (0.30 + key * 0.68 + fill * 0.28 + glow_tag * 0.16)
                    + vec3(0.95, 0.96, 1.0) * (metal_spec * 0.45)
                let lit_em = albedo * 1.18 + vec3(0.18, 0.22, 0.30) * fres
                return vec4(mix(lit_std, lit_em, is_emissive), 1.0)
            }

            // ---- Mode 4: Injection Mold Stage (Demold Draft Heatmap / DFM Morph / Moldflow) ----
            if kind > 3.5 && kind < 4.5 {
                let morph_t = self.u_extra.x
                let draft_on = self.u_extra.y
                let fillet_on = self.u_extra.z
                let pass_on = self.u_extra.w
                let edge_sharp = clamp(self.v_ch_a, 0.0, 1.0)
                let ny = n_raw.y
                let abs_ny = abs(ny)

                // Real geometric draft-angle & undercut detection from world normals:
                //   safe emerald (>=1.5° pull) | warm amber (vertical/low draft) | coral undercut (downward side pocket)
                let is_undercut = step(0.10, -ny) * (1.0 - step(0.72, abs_ny))
                let is_low_draft = (1.0 - step(0.026177, abs_ny)) * (1.0 - is_undercut)
                let c_safe = vec3(0.22, 0.78, 0.56)
                let c_warn = vec3(0.94, 0.76, 0.24)
                let c_undercut = vec3(0.95, 0.36, 0.34)
                let c_cyan = vec3(0.24, 0.88, 0.98)
                let c_gold = vec3(0.98, 0.82, 0.30)

                // Demold Draft Heatmap base
                let heat_base = mix(mix(c_safe, c_warn, is_low_draft), c_undercut, is_undercut)
                let draft_show = self.u_flags.w
                let demold_albedo = mix(vec3(0.32, 0.74, 0.62), heat_base, draft_show)

                // Glowing cyan parting line band at midline (u_color.x = parting_y, u_color.y = show_parting)
                let p_dist = abs(self.v_world.y - self.u_color.x)
                let parting_band = (1.0 - smoothstep(0.0, 0.055, p_dist)) * self.u_color.y

                // The geometry already includes applied operations. Do not
                // simulate a second taper or recolour a pending edit as safe.
                let morph_albedo = mix(vec3(0.42,0.64,0.78),heat_base,0.36)
                // Submode 2: Animated Moldflow Wavefront (progress = morph_t)
                let flow_r = clamp(self.v_ch_b, 0.0, 2.0)
                let filled = step(flow_r, morph_t) * step(0.000001,morph_t)
                let wave_edge = (1.0 - smoothstep(0.0, 0.06, abs(flow_r - morph_t))) * step(0.03, morph_t)
                let mf_col = mix(vec3(0.16, 0.24, 0.38), self.heat_ramp(clamp(self.v_ch_a,0.0,1.0)), filled)
                let regular = mix(mf_col, vec3(1.0, 0.90, 0.45), wave_edge * 0.9)
                // In the meeting view ch_a is signed distance from the
                // computed trace in the triangle plane. For vent review it
                // is the normalized time in the last tenth of filling.
                let seam = 1.0 - smoothstep(0.45,1.0,abs(self.v_ch_a))
                let late = step(0.0,self.v_ch_a)
                let risk = mix(seam,late,step(1.5,self.u_extra.y))
                let accent = mix(vec3(1.0,0.68,0.16),vec3(1.0,0.13,0.08),edge_sharp)
                let tint = mix(vec3(1.0,0.28,0.19),accent,step(1.5,self.u_extra.y))
                let visible_front = mix(vec3(0.17,0.24,0.36),vec3(0.46,0.65,0.74),filled)
                let risk_col = mix(visible_front,tint,risk*filled)
                let moldflow_albedo = mix(regular,risk_col,step(0.5,self.u_extra.y))

                // Submode 3: LD-19 Cooling & 5x Warpage Thermal Displacement Heatmap (v_ch_b = 0..1)
                let w_val = clamp(self.v_ch_b, 0.0, 1.0)
                let w_c0 = vec3(0.16, 0.56, 0.94)
                let w_c1 = vec3(0.22, 0.84, 0.72)
                let w_c2 = vec3(0.96, 0.72, 0.22)
                let w_c3 = vec3(0.96, 0.30, 0.28)
                let wb1 = mix(w_c0, w_c1, smoothstep(0.0, 0.35, w_val))
                let wb2 = mix(wb1, w_c2, smoothstep(0.35, 0.68, w_val))
                let warp_heat = mix(wb2, w_c3, smoothstep(0.68, 0.98, w_val))
                let warp_albedo = mix(vec3(0.56, 0.62, 0.70), warp_heat, draft_show)

                let mode_a = mix(demold_albedo, morph_albedo, step(0.5, submode))
                let mode_b = mix(mode_a, moldflow_albedo, step(1.5, submode))
                let mode_c = mix(mode_b, warp_albedo, step(2.5, submode))
                let albedo = mix(mode_c, c_cyan, parting_band * (1.0 - step(0.5, submode)) * 0.92)

                let diff = key * 0.62 + fill * 0.28 + back_l * 0.14
                let lit = albedo * (0.34 + diff)
                    + vec3(0.95, 0.98, 1.0) * (spec * 0.28)
                    + c_cyan * (fres * 0.16 + parting_band * 0.25)
                return vec4(lit, 1.0)
            }

            // ---- Mode 5: CNC 6061 Machined Aluminum Part ----
            if kind > 4.5 && kind < 5.5 {
                let sharp_flag = smoothstep(0.84, 0.98, clamp(self.v_ch_a, 0.0, 1.0)) * submode
                let alu = vec3(0.75, 0.82, 0.90)
                let alert = vec3(0.96, 0.34, 0.32)
                let albedo = mix(alu, alert, sharp_flag * 0.88)
                let metal_spec = pow(max(dot(n, half_v), 0.0), 64.0)
                let diff = key * 0.64 + fill * 0.30 + back_l * 0.16
                let lit = albedo * (0.32 + diff)
                    + vec3(0.92, 0.97, 1.0) * (metal_spec * 0.42)
                    + vec3(0.35, 0.78, 1.0) * (fres * 0.24)
                return vec4(lit, 1.0)
            }

            // ---- Mode 6: SLA Optical Smooth Photopolymer Resin (High-Res Solid + Subtle Micro-Layer Sheen + Razor UV Clip!) ----
            if kind > 5.5 && kind < 6.5 {
                let cure_mode = self.u_extra.x
                let cure_y = self.u_extra.y
                let uv_boost = max(self.u_extra.z, 0.55)
                if cure_mode > 0.5 && self.v_world.y < cure_y {
                    discard()
                }
                if cure_mode < -0.5 && self.v_world.y > cure_y {
                    discard()
                }

                // Smooth satin translucent-amethyst photopolymer resin + subtle realistic 0.05mm optical micro-layer sheen
                // (reveals fine contour stepping ONLY on near-horizontal shallow slopes abs(ny) > 0.75; zero blocky voxels!)
                let z_wave = sin(self.v_world.y * 220.0)
                let shallow = smoothstep(0.74, 0.96, abs(n_raw.y))
                let micro_sheen = 1.0 + z_wave * (0.016 + 0.052 * shallow)

                let resin_outer = vec3(0.66, 0.49, 0.96) * micro_sheen
                let is_backface = 1.0 - step(0.0, facing)
                let resin_inner = vec3(0.32, 0.21, 0.56) * micro_sheen
                let inner_tint = mix(resin_outer, resin_inner, is_backface * cut_on)

                let diff = key * 0.62 + fill * 0.28 + back_l * 0.18
                let glossy = pow(max(dot(n, half_v), 0.0), 56.0)
                let rim_band = (1.0 - smoothstep(0.0, 0.042, abs(d_cut))) * cut_on

                // Incandescent 405nm / 355nm active curing meniscus right along world_y == cure_y!
                let cure_on = step(0.5, abs(cure_mode))
                let cure_band = (1.0 - smoothstep(0.0, 0.028, abs(self.v_world.y - cure_y))) * cure_on
                let uv_edge_col = mix(
                    vec3(0.90, 0.80, 1.00), // 355nm Top-Down Laser meniscus violet-white
                    vec3(0.42, 0.94, 1.00), // 405nm Bottom-Up MSLA electric cyan-violet
                    step(0.0, cure_mode)
                ) * (0.95 + 0.35 * uv_boost)

                let lit = inner_tint * (0.35 + diff)
                    + vec3(0.96, 0.92, 1.0) * (glossy * 0.44)
                    + vec3(0.64, 0.54, 1.0) * (fres * 0.34)
                let with_sec = mix(lit, vec3(0.28, 0.90, 0.96), rim_band * 0.88)
                let with_uv = mix(with_sec, uv_edge_col, cure_band * 0.92)
                return vec4(with_uv, 1.0)
            }

            // ---- Mode 7: LD-19 3D Cooling Water Channels (Inlet Cyan-Blue 38°C -> Outlet Coral-Orange 54°C) ----
            if kind > 6.5 && kind < 7.5 {
                let tt = clamp(self.v_ch_b, 0.0, 1.0)
                let c_in = vec3(0.18, 0.82, 0.98)
                let c_mid = vec3(0.36, 0.86, 0.76)
                let c_warm = vec3(0.96, 0.72, 0.34)
                let c_out = vec3(0.96, 0.42, 0.28)
                let t1 = mix(c_in, c_mid, smoothstep(0.0, 0.36, tt))
                let t2 = mix(t1, c_warm, smoothstep(0.36, 0.72, tt))
                let pipe_col = mix(t2, c_out, smoothstep(0.72, 1.0, tt))
                let diff = key * 0.58 + fill * 0.28 + back_l * 0.16
                let wet_spec = pow(max(dot(n, half_v), 0.0), 56.0)
                let lit = pipe_col * (0.40 + diff)
                    + vec3(1.0, 0.98, 0.95) * (wet_spec * 0.48)
                    + pipe_col * (fres * 0.26)
                return vec4(lit, 1.0)
            }

            // ---- Mode 8: v2.6 True Stacked SLA Cured Layer-Tile Slabs + Honeycomb Lattice + UV Tile Matrix + Laser Hatch ----
            if kind > 7.5 {
                let tag = self.v_ch_a
                let layer_band = self.v_ch_b
                let uv_boost = max(self.u_extra.z, 0.45)

                let c_wall = vec3(0.58, 0.38, 0.92) + vec3(0.05, 0.04, 0.07) * layer_band
                let c_honey = vec3(0.16, 0.86, 0.90)
                let c_active_cap = vec3(0.46, 0.92, 1.00) * (0.85 + 0.35 * uv_boost)
                let c_uv_wall = vec3(0.46, 0.94, 1.00) * (0.88 + 0.32 * uv_boost)
                let c_uv_honey = vec3(0.18, 0.96, 0.82) * (0.88 + 0.32 * uv_boost)
                let c_laser_done = vec3(0.92, 0.82, 1.00) * 1.18
                let c_laser_todo = vec3(0.26, 0.24, 0.44)
                let c_alert = vec3(0.98, 0.28, 0.30) * 1.15

                let m1 = mix(c_wall, c_honey, step(0.5, tag))
                let m2 = mix(m1, c_active_cap, step(1.5, tag))
                let m3 = mix(m2, c_uv_wall, step(2.5, tag))
                let m4 = mix(m3, c_uv_honey, step(3.5, tag))
                let m5 = mix(m4, c_laser_done, step(4.5, tag))
                let m6 = mix(m5, c_laser_todo, step(5.5, tag))
                let albedo = mix(m6, c_alert, step(6.5, tag))

                let is_emissive = step(1.5, tag) * (1.0 - step(5.5, tag) * (1.0 - step(6.5, tag)))
                let diff = key * 0.64 + fill * 0.28 + back_l * 0.16
                let glossy = pow(max(dot(n, half_v), 0.0), 48.0)
                let lit_slab = albedo * (0.34 + diff)
                    + vec3(0.94, 0.92, 1.0) * (glossy * 0.34)
                    + vec3(0.60, 0.50, 1.0) * (fres * 0.24)
                let lit_em = albedo * 1.05 + vec3(0.16, 0.22, 0.28) * fres
                return vec4(mix(lit_slab, lit_em, is_emissive), 1.0)
            }

            // ---- Mode 0: Universal Assembly3D Part PBR + Live Von Mises FEA Stress Heatmap ----
            let fea_on = step(0.5, self.u_extra.x)
            let s_val = clamp(self.u_extra.y, 0.0, 1.25)
            let f_blue = vec3(0.14, 0.44, 0.96)
            let f_cyan = vec3(0.16, 0.80, 0.90)
            let f_green = vec3(0.24, 0.84, 0.54)
            let f_amber = vec3(0.98, 0.74, 0.20)
            let f_red = vec3(0.98, 0.22, 0.24)
            let fc1 = mix(f_blue, f_cyan, smoothstep(0.05, 0.30, s_val))
            let fc2 = mix(fc1, f_green, smoothstep(0.30, 0.54, s_val))
            let fc3 = mix(fc2, f_amber, smoothstep(0.54, 0.78, s_val))
            let fea_col = mix(fc3, f_red, step(1.000001, s_val))
            let hot_glow = smoothstep(1.0, 1.10, s_val) * fea_on

            let albedo = mix(self.u_color.xyz, fea_col, fea_on)
            let diff = key * 0.62 + fill * 0.26 + back_l * 0.12
            let is_backface = 1.0 - step(0.0, facing)
            let cavity_albedo = mix(albedo, albedo * 0.52 + vec3(0.10, 0.12, 0.16), is_backface * cut_on)
            let lit = cavity_albedo * (0.32 + diff)
                + vec3(0.96, 0.98, 1.0) * (spec * 0.26)
                + vec3(0.55, 0.78, 1.0) * (fres * (0.14 + selected * 0.45))
                + vec3(0.98, 0.24, 0.20) * (hot_glow * 0.28)

            let rim_band = (1.0 - smoothstep(0.0, 0.085, abs(d_cut))) * cut_on
            let amber_rim = vec3(1.0, 0.80, 0.34) * (1.05 + spec * 0.35)
            let final_rgb = mix(lit, amber_rim, rim_band * 0.94) + vec3(0.10, 0.22, 0.32) * (selected * 0.35)
            return vec4(final_rgb, 1.0)
        }

        fragment: fn() {
            self.fb0 = self.pixel()
        }
    }

    // Pass 2: Multi-Tint Translucent Frosted-Glass / Ghost Shell Shader:
    //   u_clip.x == 0.0 -> Full translucent ghost tinted by u_tint (Interior shells, Mold Cavity, Violet Original Ghost, 6061 Billet Ghost, SLA Resin Vat Liquid!)
    //   u_clip.x == 1.0 -> Section cut ghost (coord >= thresh discarded)
    //   u_clip.x == 2.0 -> FabBeads upper unprinted ghost (v_world.y <= thresh discarded)
    mod.draw.DrawV2Ghost = mod.std.set_type_default() do #(DrawV2Ghost::script_shader(vm)){
        alpha_blend: true
        depth_write: false
        cull_mode: @Back

        vertex_pos: vertex_position(vec4f)
        fb0: fragment_output(0, vec4f)
        draw_call: uniform_buffer(draw.DrawCallUniforms)
        draw_pass: uniform_buffer(draw.DrawPassUniforms)
        draw_list: uniform_buffer(draw.DrawListUniforms)
        geom: vertex_buffer(geom.IcoVertex, geom.IcoGeom)

        v_world: varying(vec3f)
        v_normal: varying(vec3f)

        vertex: fn() {
            let p = vec4(self.geom.pos.x, self.geom.pos.y, self.geom.pos.z, 1.0)
            let n = vec4(self.geom.normal.x, self.geom.normal.y, self.geom.normal.z, 0.0)
            let world = self.model * p
            self.v_world = world.xyz
            self.v_normal = (self.model * n).xyz
            let view_pos = self.draw_pass.camera_view * world
            self.vertex_pos = self.draw_pass.camera_projection * view_pos
        }

        pixel: fn() {
            let gmode = self.u_clip.x
            let thresh = self.u_clip.y
            let axis = self.u_clip.z

            if gmode > 0.5 && gmode < 1.5 {
                let coord = mix(
                    mix(self.v_world.x, self.v_world.z, step(0.5, axis)),
                    self.v_world.y,
                    step(1.5, axis)
                )
                if self.u_clip.w < -0.5 && coord <= thresh {
                    discard()
                }
                if self.u_clip.w >= -0.5 && coord >= thresh {
                    discard()
                }
            }
            if gmode > 1.5 && gmode < 2.5 {
                if self.v_world.y <= thresh {
                    discard()
                }
            }
            if gmode > 3.5 {
                let cut_coord = mix(mix(self.v_world.x, self.v_world.z, step(0.5, axis)), self.v_world.y, step(1.5, axis))
                if self.u_clip.w < -0.5 && cut_coord > thresh {
                    discard()
                }
                if self.u_clip.w > 0.5 && cut_coord < thresh {
                    discard()
                }
                if gmode > 4.5 {
                    if abs(dot(self.v_world, self.u_region.xyz) - self.u_region.w) > 0.00002 {
                        discard()
                    }
                } else {
                    if length(self.v_world - self.u_region.xyz) > self.u_region.w {
                        discard()
                    }
                }
                return vec4(self.u_tint.xyz * 0.72, 0.72)
            }
            if gmode > 2.5 {
                if self.v_world.y >= thresh {
                    discard()
                }
            }
            if self.u_clip.w > 0.5 && self.u_clip.w < 1.5 && self.v_world.x < 0.0 {
                discard()
            }
            if self.u_clip.w > 1.5 && self.v_world.z > 0.0 {
                discard()
            }

            let cam_world = self.draw_pass.camera_inv * vec4(0.0, 0.0, 0.0, 1.0)
            let cam_pos = cam_world.xyz / max(cam_world.w, 0.00001)
            let view_dir = normalize(cam_pos - self.v_world)
            let n_raw = normalize(self.v_normal)
            let side_sign = step(0.0, dot(n_raw, view_dir)) * 2.0 - 1.0
            let n = n_raw * side_sign

            let fres = pow(clamp(1.0 - max(dot(n, view_dir), 0.0), 0.0, 1.0), 1.85)
            let key = max(dot(n, normalize(vec3(-0.35, 0.80, 0.48))), 0.0)
            let base_rgb = self.u_tint.xyz
            let base_alpha = max(self.u_tint.w, 0.08)
            let lit_rgb = mix(base_rgb * 0.65, base_rgb * 1.25 + vec3(0.18, 0.20, 0.24), fres * 0.80 + key * 0.22)
            let alpha = clamp(base_alpha * (0.58 + fres * 1.15) + key * 0.05, 0.06, 0.68)
            return vec4(lit_rgb * alpha, alpha)
        }

        fragment: fn() {
            self.fb0 = self.pixel()
        }
    }

    mod.widgets.SolidViewport3DBase = #(SolidViewport3D::register_widget(vm))
    mod.widgets.SolidViewport3D = set_type_default() do mod.widgets.SolidViewport3DBase{
        width: Fill
        height: Fill
        draw_image +: {
            scene_texture: texture_2d(float)
            pixel: fn() {
                return self.scene_texture.sample(self.pos)
            }
        }
        draw_text +: {
            color: #xf3f4f6
            text_style: theme.font_regular{ font_size: 9.2 }
        }
    }
}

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

    fn scrubber_ratio_from_y(&self, abs_y: f64) -> f32 {
        // The hit rectangle extends 8 px above and below the visible
        // rail. The drawn track is inset another 24 px at both ends.
        let track_top = self.scrubber_rect.pos.y + 32.0;
        let track_bot = self.scrubber_rect.pos.y + self.scrubber_rect.size.y - 32.0;
        let span = (track_bot - track_top).max(40.0);
        ((track_bot - abs_y) / span).clamp(0., 1.0) as f32
    }

    fn layer_from_scrubber_y(&self, abs_y: f64) -> u32 {
        let total = self.beads_data.as_ref().map_or(1, |b| b.layer_count.max(1));
        let ratio = self.scrubber_ratio_from_y(abs_y);
        1 + (ratio * (total - 1) as f32).round() as u32
    }

    fn pick_part_and_hit_at(&self,abs:Vec2d)->Option<(String,[f32;3])>{
        let (part,point)=self.pick_part(abs)?;
        Some((part,point?))
    }
    fn pick_part(&self, abs: Vec2d) -> Option<(String, Option<[f32; 3]>)> {
        if !matches!(
            self.scene_mode,
            SceneMode::Assembly3D
                | SceneMode::AdaptUnit3D
                | SceneMode::DatumLock3D
                | SceneMode::PhysicalFit3D
        ) || self.last_rect.size.x < 4.0
        {
            return None;
        }
        let aspect = (self.last_rect.size.x / self.last_rect.size.y) as f32;
        let view = self.display_view();
        let proj = self.display_projection(aspect);
        let (ray_orig, ray_dir) = screen_ray(abs, self.last_rect, &view, &proj)?;

        let mut best_t = f32::INFINITY;
        let mut best_id: Option<String> = None;
        let mut fallback_t = f32::INFINITY;
        let mut fallback_id: Option<String> = None;
        let clip=self.section_plane();

        if self.scene_mode == SceneMode::AdaptUnit3D {
            for ug in &self.unit_group_parts {
                let off = ug.plate_offset;
                let pad = 0.025f32;
                let bmin = [
                    ug.bbox_min[0] + off[0] - pad,
                    ug.bbox_min[1] + off[1] - pad,
                    ug.bbox_min[2] + off[2] - pad,
                ];
                let bmax = [
                    ug.bbox_max[0] + off[0] + pad,
                    ug.bbox_max[1] + off[1] + pad,
                    ug.bbox_max[2] + off[2] + pad,
                ];
                let Some(t_box) = ray_aabb(ray_orig, ray_dir, bmin, bmax) else {
                    continue;
                };
                if ug.tris_local.is_empty() && t_box < fallback_t {
                    fallback_t = t_box;
                    fallback_id = Some(ug.part_id.clone());
                }
                if t_box >= best_t {
                    continue;
                }
                for tri in &ug.tris_local {
                    let p0 = [tri[0][0] + off[0], tri[0][1] + off[1], tri[0][2] + off[2]];
                    let p1 = [tri[1][0] + off[0], tri[1][1] + off[1], tri[1][2] + off[2]];
                    let p2 = [tri[2][0] + off[0], tri[2][1] + off[1], tri[2][2] + off[2]];
                    if let Some(t) = ray_triangle(ray_orig, ray_dir, p0, p1, p2) {
                        if t < best_t {
                            best_t = t;
                            best_id = Some(ug.part_id.clone());
                        }
                    }
                }
            }
            return Some((best_id.or(fallback_id)?,None));
        }

        for part in &self.gpu_parts {
            if self.ghosted(&part.part_id){continue;}
            if self.scene_mode == SceneMode::Assembly3D
                && self.view_mode == PeelViewMode::Interior
                && part.is_outer_cover
            {
                continue;
            }
            let (ray_orig,ray_dir)=self.joint_ray(&part.part_id,ray_orig,ray_dir);
            let flex=if self.scene_mode==SceneMode::PhysicalFit3D{fit_view::active(part,&self.physical_fit)}else{None};
            let (lo,hi,tris)=if let Some(f)=flex{(f.lo,f.hi,&f.tris)}
                else{(part.bbox_min,part.bbox_max,&part.tris_world)};
            let off = part.current_offset;
            let pad = if part.is_tiny_hardware { 0.03 } else { 0.0 };
            let bmin = [
                lo[0] + off[0] - pad,
                lo[1] + off[1] - pad,
                lo[2] + off[2] - pad,
            ];
            let bmax = [
                hi[0] + off[0] + pad,
                hi[1] + off[1] + pad,
                hi[2] + off[2] + pad,
            ];
            let Some(t_box) = ray_aabb(ray_orig, ray_dir, bmin, bmax) else {
                continue;
            };
            if tris.is_empty() && t_box < fallback_t {
                fallback_t = t_box;
                fallback_id = Some(part.part_id.clone());
            }
            if t_box >= best_t {
                continue;
            }
            for tri in tris {
                let p0 = [tri[0][0] + off[0], tri[0][1] + off[1], tri[0][2] + off[2]];
                let p1 = [tri[1][0] + off[0], tri[1][1] + off[1], tri[1][2] + off[2]];
                let p2 = [tri[2][0] + off[0], tri[2][1] + off[1], tri[2][2] + off[2]];
                if let Some(t) = ray_triangle(ray_orig, ray_dir, p0, p1, p2) {
                    if t < best_t && !clip.is_some_and(|p|p.clipped(std::array::from_fn(|i|ray_orig[i]+ray_dir[i]*t))){
                        best_t = t;
                        best_id = Some(part.part_id.clone());
                    }
                }
            }
        }
        let Some(id) = best_id else {
            if clip.is_some() || self.painting() || self.scene_mode==SceneMode::PhysicalFit3D{return None;}
            // Only placeholders may use their bounds. A ray through a hole
            // in a real mesh must not select it or open its surface menu.
            return Some((fallback_id?,None));
        };
        let point = if matches!(self.scene_mode, SceneMode::Assembly3D | SceneMode::DatumLock3D) {
            let off=self.gpu_parts.iter().find(|p|p.part_id==id)?.current_offset;
            let p:[f32;3]=std::array::from_fn(|i|(ray_orig[i]+ray_dir[i]*best_t-off[i])/self.assembly_scale);
            let c=self.assembly_center_mm;
            Some([c[0]+p[0],c[1]-p[2],c[2]+p[1]])
        }else{
            Some(std::array::from_fn(|i|ray_orig[i]+ray_dir[i]*best_t))
        };
        Some((id,point))
    }
}

impl Widget for SolidViewport3D {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        if rect.size.x < 4.0 || rect.size.y < 4.0 {
            return DrawStep::done();
        }
        self.last_rect = rect;

        let aspect = (rect.size.x / rect.size.y) as f32;
        let view = self.display_view();
        let proj = self.display_projection(aspect);
        self.pass.set_camera(cx, view, proj);

        cx.make_child_pass(&self.pass);
        cx.begin_pass(&self.pass, None);
        self.draw_list.begin_always(cx);
        self.draw_scene(cx);
        self.draw_list.end(cx);
        cx.end_pass(&self.pass);

        self.draw_image.draw_vars.set_texture(0, &self.color_texture);
        self.draw_image.draw_abs(cx, rect);
        self.area = self.draw_image.area();
        cx.set_pass_area(&self.pass, self.area);

        if self.recording.is_some() {
            self.draw_recording_marks(cx,rect,&view,&proj);
        } else {
            self.draw_2d_overlay(cx, rect, &view, &proj);
            self.draw_prompt_link(cx,rect);
            self.draw_cube(cx);
        }
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(fe) | Hit::FingerHoverOver(fe) => {
                cx.set_cursor(if self.cube_hit(fe.abs).is_some() {
                    MouseCursor::Hand
                } else {
                    MouseCursor::Grab
                });
            }
            Hit::FingerDown(fe) => {
                self.cam_animating = false;
                self.down_pos = fe.abs;
                self.last_pos = fe.abs;
                self.down_tap_count = fe.tap_count;
                if !fe.modifiers.shift && !fe.device.mouse_button().is_some_and(|b|b.is_secondary()) {
                    if let Some(view) = self.cube_hit(fe.abs) {
                        self.drag_mode = DragMode::Cube(view);
                        return;
                    }
                }
                if !fe.modifiers.shift && !fe.device.mouse_button().is_some_and(|b|b.is_secondary())
                    && self.motion_down(cx,fe.abs){return}
                if let Some(gate)=self.gate_near(fe.abs){
                    self.drag_mode=DragMode::Gate(gate);cx.set_cursor(MouseCursor::Move);return;
                }
                if self.scene_mode == SceneMode::FabBeads3D
                    && self.beads_data.is_some()
                    && self.bay_report.is_none()
                    && self.scrubber_rect.contains(fe.abs)
                {
                    self.drag_mode = DragMode::LayerScrub;
                    let layer = self.layer_from_scrubber_y(fe.abs.y);
                    self.active_layer = layer;
                    self.beads_dirty = true;
                    cx.widget_action(self.widget_uid(), Viewport3DAction::BeadLayerChanged { layer });
                    cx.set_cursor(MouseCursor::NsResize);
                    self.area.redraw(cx);
                    return;
                }
                if self.scene_mode == SceneMode::Sla3D && self.scrubber_rect.contains(fe.abs) {
                    self.drag_mode = DragMode::LayerScrub;
                    let t = self.scrubber_ratio_from_y(fe.abs.y);
                    self.sla_state.phase_t = t;
                    cx.widget_action(self.widget_uid(), Viewport3DAction::SlaLayerChanged { t });
                    cx.set_cursor(MouseCursor::NsResize);
                    self.area.redraw(cx);
                    return;
                }
                if fe.modifiers.shift || fe.device.mouse_button().is_some_and(|b| b.is_secondary()) {
                    self.drag_mode = DragMode::Pan;
                    cx.set_cursor(MouseCursor::Move);
                } else {
                    self.drag_mode = DragMode::Orbit;
                    cx.set_cursor(MouseCursor::Grabbing);
                }
            }
            Hit::FingerMove(fe) => {
                let dx = (fe.abs.x - self.last_pos.x) as f32;
                let dy = (fe.abs.y - self.last_pos.y) as f32;
                self.last_pos = fe.abs;
                match self.drag_mode {
                    DragMode::MotionTrack|DragMode::Joint(_)|DragMode::Snap(_,_)=>self.motion_drag(cx,fe.abs),
                    DragMode::Gate(gate)=>self.emit_gate(cx,gate,fe.abs,false),
                    DragMode::Orbit => {
                        self.cam.yaw -= dx * 0.0085;
                        self.cam.pitch = if self.scene_mode == SceneMode::Assembly3D {
                            let limit = std::f32::consts::FRAC_PI_2;
                            (self.cam.pitch + dy * 0.0085).clamp(-limit, limit)
                        } else {
                            (self.cam.pitch + dy * 0.0085).clamp(-1.35, 1.38)
                        };
                        cx.widget_action(
                            self.widget_uid(),
                            Viewport3DAction::CameraChanged {
                                yaw: self.cam.yaw,
                                pitch: self.cam.pitch,
                                distance: self.cam.distance,
                                pan_x: self.cam.pan_x,
                                pan_y: self.cam.pan_y,
                            },
                        );
                        self.area.redraw(cx);
                    }
                    DragMode::Pan => {
                        let unit = if self.scene_mode == SceneMode::Assembly3D {
                            let size = self.last_rect.size;
                            self.cam.distance * 2. * 18_f32.to_radians().tan()
                                / size.x.min(size.y).max(1.) as f32
                        } else {
                            0.004
                        };
                        self.cam.pan_x = (self.cam.pan_x - dx * unit).clamp(-2.0, 2.0);
                        self.cam.pan_y = (self.cam.pan_y + dy * unit).clamp(-1.5, 1.5);
                        cx.widget_action(
                            self.widget_uid(),
                            Viewport3DAction::CameraChanged {
                                yaw: self.cam.yaw,
                                pitch: self.cam.pitch,
                                distance: self.cam.distance,
                                pan_x: self.cam.pan_x,
                                pan_y: self.cam.pan_y,
                            },
                        );
                        self.area.redraw(cx);
                    }
                    DragMode::LayerScrub => {
                        if self.scene_mode == SceneMode::Sla3D {
                            let t = self.scrubber_ratio_from_y(fe.abs.y);
                            if (t - self.sla_state.phase_t).abs() > f32::EPSILON {
                                self.sla_state.phase_t = t;
                                cx.widget_action(
                                    self.widget_uid(),
                                    Viewport3DAction::SlaLayerChanged { t },
                                );
                                self.area.redraw(cx);
                            }
                        } else {
                            let layer = self.layer_from_scrubber_y(fe.abs.y);
                            if layer != self.active_layer {
                                self.active_layer = layer;
                                self.beads_dirty = true;
                                cx.widget_action(
                                    self.widget_uid(),
                                    Viewport3DAction::BeadLayerChanged { layer },
                                );
                                self.area.redraw(cx);
                            }
                        }
                    }
                    DragMode::None | DragMode::Cube(_) => {}
                }
            }
            Hit::FingerUp(fe) => {
                let moved = ((fe.abs.x - self.down_pos.x).powi(2)
                    + (fe.abs.y - self.down_pos.y).powi(2))
                .sqrt();
                if self.scene_mode==SceneMode::WallSizing3D && self.wall_picker.is_some() && moved<8. {
                    let hit=self.pick_wall(fe.abs);
                    cx.widget_action(self.widget_uid(),Viewport3DAction::WallPicked{part:self.wall_sizing.part_id.clone(),hit});
                }
                if let DragMode::Cube(view) = self.drag_mode {
                    if self.cube_hit(fe.abs) == Some(view) {
                        cx.widget_action(self.widget_uid(), Viewport3DAction::CameraView(view));
                    }
                }
                if matches!(self.drag_mode,DragMode::MotionTrack|DragMode::Joint(_)|DragMode::Snap(_,_)){self.motion_drag(cx,fe.abs);}
                if let DragMode::Gate(gate)=self.drag_mode{
                    self.emit_gate(cx,gate,fe.abs,true);
                }
                if self.drag_mode == DragMode::Orbit
                    && !(self.scene_mode == SceneMode::Assembly3D && self.source_only)
                    && moved < 12.0
                    && matches!(
                        self.scene_mode,
                        SceneMode::Assembly3D
                            | SceneMode::AdaptUnit3D
                            | SceneMode::DatumLock3D
                            | SceneMode::PhysicalFit3D
                    )
                {
                    if let Some((pid, hit_world)) = self.pick_part(fe.abs) {
                        if let (true,Some(point))=(self.painting(),hit_world) {
                            cx.widget_action(
                                self.widget_uid(),
                                Viewport3DAction::SpatialPinDropped {
                                    part_id: pid,
                                    world_pos: point,
                                },
                            );
                        } else if !self.painting() {
                            let now = Cx::monotonic_now();
                            let dist_last = ((fe.abs.x - self.last_click_pos.x).powi(2)
                                + (fe.abs.y - self.last_click_pos.y).powi(2))
                            .sqrt();
                            let within_window = (now - self.last_click_time) < 0.60;
                            let dbl = (within_window
                                && (pid == self.last_click_part || dist_last < 16.0))
                                || self.down_tap_count >= 2
                                || fe.tap_count >= 2;
                            if dbl {
                                self.last_click_time = 0.0;
                                self.last_click_part.clear();
                            } else {
                                self.last_click_part = pid.clone();
                                self.last_click_time = now;
                                self.last_click_pos = fe.abs;
                            }
                            cx.widget_action(
                                self.widget_uid(),
                                Viewport3DAction::PartClicked {
                                    part_id: pid,
                                    double_click: dbl,
                                    surface_mm:hit_world,
                                },
                            );
                        }
                    }
                }
                self.drag_mode = DragMode::None;
                cx.set_cursor(MouseCursor::Grab);
            }
            Hit::FingerScroll(fe) if fe.scroll.y != 0.0 => {
                self.cam_animating = false;
                let factor = if fe.scroll.y > 0.0 { 1.08 } else { 1.0 / 1.08 };
                self.cam.distance = (self.cam.distance * factor).clamp(1.6, 12.0);
                cx.widget_action(
                    self.widget_uid(),
                    Viewport3DAction::CameraChanged {
                        yaw: self.cam.yaw,
                        pitch: self.cam.pitch,
                        distance: self.cam.distance,
                        pan_x: self.cam.pan_x,
                        pan_y: self.cam.pan_y,
                    },
                );
                self.area.redraw(cx);
            }
            _ => {}
        }
    }
}

// =========================================================================
// 2D Overlay Callout & Matrix Helpers
// =========================================================================

fn draw_legend_box(v: &mut DrawVector, x: f32, y: f32, w: f32, h: f32) {
    v.clear();
    v.rounded_rect(x, y, w, h, 6.0);
    v.set_color_hex(0x1d1f26, 0.93);
    v.fill();
    v.clear();
    v.rounded_rect(x, y, w, h, 6.0);
    v.set_color_hex(0x3a3d4a, 0.85);
    v.stroke(1.0);
}

#[allow(clippy::too_many_arguments)]
fn draw_callout_card(
    v: &mut DrawVector,
    labels: &mut Vec<(f32, f32, String, u32, f32)>,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    bw: f32,
    bh: f32,
    accent: u32,
    title: String,
    sub: String,
) {
    let ex = bx;
    let ey = by + bh * 0.5;
    v.clear();
    v.move_to(ax, ay);
    v.line_to(ex - 16.0, ey);
    v.line_to(ex, ey);
    v.set_color_hex(0x0f1014, 0.85);
    v.stroke(3.4);
    v.clear();
    v.move_to(ax, ay);
    v.line_to(ex - 16.0, ey);
    v.line_to(ex, ey);
    v.set_color_hex(accent, 0.95);
    v.stroke(1.4);

    v.clear();
    v.circle(ax, ay, 4.2);
    v.set_color_hex(0x14161c, 1.0);
    v.fill();
    v.clear();
    v.circle(ax, ay, 4.2);
    v.set_color_hex(accent, 1.0);
    v.stroke(1.5);

    v.clear();
    v.rounded_rect(bx, by, bw, bh, 5.5);
    v.set_color_hex(0x1d2027, 0.94);
    v.fill();
    v.clear();
    v.rounded_rect(bx, by, bw, bh, 5.5);
    v.set_color_hex(accent, 0.78);
    v.stroke(1.1);
    labels.push((bx + 10.0, by + 8.0, title, accent, 8.2));
    labels.push((bx + 10.0, by + 23.0, sub, 0xc8ceda, 7.6));
}

#[allow(clippy::too_many_arguments)]
fn draw_callout_card_left(
    v: &mut DrawVector,
    labels: &mut Vec<(f32, f32, String, u32, f32)>,
    ax: f32,
    ay: f32,
    bx: f32,
    by: f32,
    bw: f32,
    bh: f32,
    accent: u32,
    title: String,
    sub: String,
) {
    let ex = bx + bw;
    let ey = by + bh * 0.5;
    v.clear();
    v.move_to(ax, ay);
    v.line_to(ex + 16.0, ey);
    v.line_to(ex, ey);
    v.set_color_hex(0x0f1014, 0.85);
    v.stroke(3.4);
    v.clear();
    v.move_to(ax, ay);
    v.line_to(ex + 16.0, ey);
    v.line_to(ex, ey);
    v.set_color_hex(accent, 0.95);
    v.stroke(1.4);

    v.clear();
    v.circle(ax, ay, 4.2);
    v.set_color_hex(0x14161c, 1.0);
    v.fill();
    v.clear();
    v.circle(ax, ay, 4.2);
    v.set_color_hex(accent, 1.0);
    v.stroke(1.5);

    v.clear();
    v.rounded_rect(bx, by, bw, bh, 5.5);
    v.set_color_hex(0x1d2027, 0.94);
    v.fill();
    v.clear();
    v.rounded_rect(bx, by, bw, bh, 5.5);
    v.set_color_hex(accent, 0.78);
    v.stroke(1.1);
    labels.push((bx + 10.0, by + 8.0, title, accent, 8.2));
    labels.push((bx + 10.0, by + 23.0, sub, 0xc8ceda, 7.6));
}

fn mat4_translate(x: f32, y: f32, z: f32) -> Mat4f {
    Mat4f::translation(vec3(x, y, z))
}

fn mat4_rot_x(rad: f32) -> Mat4f {
    let (s, c) = rad.sin_cos();
    Mat4f {
        v: [
            1.0, 0.0, 0.0, 0.0,
            0.0, c, s, 0.0,
            0.0, -s, c, 0.0,
            0.0, 0.0, 0.0, 1.0,
        ],
    }
}

fn mat4_rot_y(rad: f32) -> Mat4f {
    let (s, c) = rad.sin_cos();
    Mat4f {
        v: [
            c, 0.0, -s, 0.0,
            0.0, 1.0, 0.0, 0.0,
            s, 0.0, c, 0.0,
            0.0, 0.0, 0.0, 1.0,
        ],
    }
}

fn mat4_mul(a: &Mat4f, b: &Mat4f) -> Mat4f {
    Mat4f::mul(a, b)
}

fn truncate_cn(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let t: String = s.chars().take(max_chars).collect();
        format!("{t}…")
    }
}

fn vec3_len(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn mat4_mul_vec4(m: &Mat4f, v: [f32; 4]) -> [f32; 4] {
    let a = &m.v;
    [
        a[0] * v[0] + a[4] * v[1] + a[8] * v[2] + a[12] * v[3],
        a[1] * v[0] + a[5] * v[1] + a[9] * v[2] + a[13] * v[3],
        a[2] * v[0] + a[6] * v[1] + a[10] * v[2] + a[14] * v[3],
        a[3] * v[0] + a[7] * v[1] + a[11] * v[2] + a[15] * v[3],
    ]
}

fn project_to_screen(
    world: [f32; 3],
    view: &Mat4f,
    proj: &Mat4f,
    rect: Rect,
) -> Option<(f32, f32, f32)> {
    let vp = mat4_mul_vec4(view, [world[0], world[1], world[2], 1.0]);
    let clip = mat4_mul_vec4(proj, vp);
    if clip[3].abs() < 1e-5 {
        return None;
    }
    let ndc_x = clip[0] / clip[3];
    let ndc_y = clip[1] / clip[3];
    let ndc_z = clip[2] / clip[3];
    if !(-1.3..=1.3).contains(&ndc_x) || !(-1.3..=1.3).contains(&ndc_y) {
        return None;
    }
    let sx = rect.pos.x as f32 + (0.5 + ndc_x * 0.5) * rect.size.x as f32;
    let sy = rect.pos.y as f32 + (0.5 - ndc_y * 0.5) * rect.size.y as f32;
    Some((sx, sy, ndc_z))
}

fn screen_ray(
    abs: Vec2d,
    rect: Rect,
    view: &Mat4f,
    proj: &Mat4f,
) -> Option<([f32; 3], [f32; 3])> {
    let vp = Mat4f::mul(proj, view);
    let inv = vp.invert();
    let ndc_x = ((abs.x - rect.pos.x) / rect.size.x) as f32 * 2.0 - 1.0;
    let ndc_y = 1.0 - ((abs.y - rect.pos.y) / rect.size.y) as f32 * 2.0;
    let near = if proj.v[15] == 1. { 0. } else { -1. };
    let p_near = mat4_mul_vec4(&inv, [ndc_x, ndc_y, near, 1.0]);
    let p_far = mat4_mul_vec4(&inv, [ndc_x, ndc_y, 1.0, 1.0]);
    if p_near[3].abs() < 1e-6 || p_far[3].abs() < 1e-6 {
        return None;
    }
    let o = [p_near[0] / p_near[3], p_near[1] / p_near[3], p_near[2] / p_near[3]];
    if proj.v[15] == 1. {
        // All orthographic rays are parallel. Taking the inverse rotation
        // column avoids subtracting two unprojected positions for each pixel.
        return Some((o, [-view.v[2], -view.v[6], -view.v[10]]));
    }
    let f = [p_far[0] / p_far[3], p_far[1] / p_far[3], p_far[2] / p_far[3]];
    let d = [f[0] - o[0], f[1] - o[1], f[2] - o[2]];
    let len = vec3_len(d);
    if len < 1e-6 {
        return None;
    }
    Some((o, [d[0] / len, d[1] / len, d[2] / len]))
}

fn ray_aabb(orig: [f32; 3], dir: [f32; 3], lo: [f32; 3], hi: [f32; 3]) -> Option<f32> {
    let mut tmin = 0.0f32;
    let mut tmax = f32::INFINITY;
    for a in 0..3 {
        if dir[a].abs() < 1e-7 {
            if orig[a] < lo[a] || orig[a] > hi[a] {
                return None;
            }
        } else {
            let inv_d = 1.0 / dir[a];
            let mut t0 = (lo[a] - orig[a]) * inv_d;
            let mut t1 = (hi[a] - orig[a]) * inv_d;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            tmin = tmin.max(t0);
            tmax = tmax.min(t1);
            if tmax < tmin {
                return None;
            }
        }
    }
    Some(tmin)
}

fn ray_triangle(
    orig: [f32; 3],
    dir: [f32; 3],
    v0: [f32; 3],
    v1: [f32; 3],
    v2: [f32; 3],
) -> Option<f32> {
    let e1 = [v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]];
    let e2 = [v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]];
    let h = cross3(dir, e2);
    let a = dot3(e1, h);
    if a.abs() < 1e-7 {
        return None;
    }
    let f = 1.0 / a;
    let s = [orig[0] - v0[0], orig[1] - v0[1], orig[2] - v0[2]];
    let u = f * dot3(s, h);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross3(s, e1);
    let v = f * dot3(dir, q);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = f * dot3(e2, q);
    if t > 1e-4 {
        Some(t)
    } else {
        None
    }
}

// Rasterise the live section into horizontal strips. Parity preserves holes.
// Sampling here is only for the viewport. The archive retains the whole mesh.
fn sls_section_cap(tris:&[[[f32;3];3]],y:f32,v:&mut Vec<f32>,idx:&mut Vec<u32>){
    const RES:usize=480;
    let dz=2.2/RES as f32;
    let mut rows=vec![Vec::new();RES];
    let row=|z:f32|(((z+1.1)/dz-0.5).ceil().max(0.) as usize).min(RES);
    for t in tris{
        let mut edge=[[0.;2];2];let mut n=0;
        for j in 0..3{
            let (mut a,mut b)=(t[j],t[(j+1)%3]);
            if a[1]>b[1]{std::mem::swap(&mut a,&mut b);}
            if y<a[1] || y>=b[1]{continue;}
            let f=(y-a[1])/(b[1]-a[1]);
            edge[n]=[a[0]+f*(b[0]-a[0]),a[2]+f*(b[2]-a[2])];
            n+=1;
        }
        if n!=2{continue;}
        let [mut a,mut b]=edge;
        if a[1]>b[1]{std::mem::swap(&mut a,&mut b);}
        for j in row(a[1])..row(b[1]){
            let f=(-1.1+(j as f32+0.5)*dz-a[1])/(b[1]-a[1]);
            rows[j].push(a[0]+(b[0]-a[0])*f);
        }
    }
    for (j,r) in rows.iter_mut().enumerate(){
        if r.len()%2!=0{continue;}
        r.sort_unstable_by(f32::total_cmp);
        let z=-1.1+j as f32*dz;
        for p in r.chunks_exact(2){
            push_xz_strip_dual(v,idx,[p[0],p[1]],[z,z+dz],y+0.06,1.,5.);
        }
    }
}

/// Pick a measured boundary segment. Empty layers have no beam.
fn sls_section_hit(triangles:&[[[f32;3];3]],y:f32)->Option<[f32;3]>{
    let mut longest=0.;let mut point=None;
    for t in triangles{
        let mut first:Option<[f32;2]>=None;
        for j in 0..3{
            let (mut a,mut b)=(t[j],t[(j+1)%3]);
            if a[1]>b[1]{std::mem::swap(&mut a,&mut b);}
            if y<a[1] || y>=b[1]{continue;}
            let f=(y-a[1])/(b[1]-a[1]);
            let x=a[0]+f*(b[0]-a[0]);let z=a[2]+f*(b[2]-a[2]);
            if let Some([x0,z0])=first{
                let d=(x-x0).powi(2)+(z-z0).powi(2);
                if d>longest{longest=d;point=Some([(x+x0)/2.,y+0.069,(z+z0)/2.]);}
                break;
            }
            first=Some([x,z]);
        }
    }
    point
}

fn build_sls_bed_mesh(y_sinter:f32,[a,b,c,d]:[f32;4])->(Vec<f32>,Vec<u32>){
    let mut v=Vec::new();
    let mut i=Vec::new();
    // Only the frame is schematic. Its inner edge and the powder surface
    // use the same transformation as the parts and plan view.
    let lip=0.045;
    push_box_tagged(&mut v,&mut i,[a-lip,-0.12,c-lip],[b+lip,0.05,d+lip],1.);
    push_box_tagged(&mut v,&mut i,[a,0.05,c],[b,0.055,d],2.);
    let top=(y_sinter-0.015).max(0.06);
    push_box_tagged(&mut v,&mut i,[a-lip,top,c-lip],[b+lip,top+0.04,c],3.);
    push_box_tagged(&mut v,&mut i,[-0.26,2.38,-0.26],[0.26,2.66,0.26],1.);
    (v,i)
}

fn build_sls_laser_mesh(spot: [f32; 3]) -> (Vec<f32>, Vec<u32>) {
    let mut v = Vec::new();
    let mut i = Vec::new();
    // Glowing turquoise CO2 sintering beam from overhead galvo (0, 2.38, 0) to powder scan spot
    let origin = [0.0f32, 2.38, 0.0];
    let dx = spot[0] - origin[0];
    let dy = spot[1] - origin[1];
    let dz = spot[2] - origin[2];
    let len = (dx * dx + dy * dy + dz * dz).sqrt().max(0.01);
    let dir = [dx / len, dy / len, dz / len];
    let up = if dir[0].abs() < 0.85 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
    let u = [
        dir[1] * up[2] - dir[2] * up[1],
        dir[2] * up[0] - dir[0] * up[2],
        dir[0] * up[1] - dir[1] * up[0],
    ];
    let ul = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt().max(1e-4);
    let u = [u[0] / ul, u[1] / ul, u[2] / ul];
    let w = [
        dir[1] * u[2] - dir[2] * u[1],
        dir[2] * u[0] - dir[0] * u[2],
        dir[0] * u[1] - dir[1] * u[0],
    ];
    let sides = 8usize;
    let base = (v.len() / 8) as u32;
    for k in 0..sides {
        let ang = k as f32 * std::f32::consts::TAU / sides as f32;
        let (s, c) = ang.sin_cos();
        let n = [u[0] * c + w[0] * s, u[1] * c + w[1] * s, u[2] * c + w[2] * s];
        let r0 = 0.022;
        let r1 = 0.012;
        v.extend_from_slice(&[origin[0] + n[0] * r0, origin[1] + n[1] * r0, origin[2] + n[2] * r0, 5.0, n[0], n[1], n[2], 0.0]);
        v.extend_from_slice(&[spot[0] + n[0] * r1, spot[1] + n[1] * r1, spot[2] + n[2] * r1, 5.0, n[0], n[1], n[2], 0.0]);
    }
    for k in 0..sides as u32 {
        let kn = (k + 1) % sides as u32;
        let a = base + k * 2;
        let b = base + k * 2 + 1;
        let c = base + kn * 2;
        let d = base + kn * 2 + 1;
        i.extend_from_slice(&[a, c, d, a, d, b]);
    }
    // Bright turquoise sintering melt-pool ring on powder plane
    push_cylinder_y(&mut v, &mut i, spot[0], spot[2], spot[1], spot[1] + 0.02, 0.09, 0.06, 14, 5.0);
    (v, i)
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
