//! Draw shaders and Makepad widget registration.

use super::*;

makepad_widgets::script_mod! {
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
