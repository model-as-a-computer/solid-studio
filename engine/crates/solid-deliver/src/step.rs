use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct StepBoxSolid {
    pub name: String,
    pub origin: [f64; 3],
    pub dims_mm: [f64; 3],
}

/// Write a faceted AP242 solid using the original triangles. Preserve
/// vertex identity and small coordinates when a part straddles zero.
pub fn write_faceted_brep_step(
    out_path: &Path,
    part_name: &str,
    description: &str,
    solids: &[(String, Vec<[[f64; 3]; 3]>)],
) -> Result<(), String> {
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if solids.is_empty() || solids.iter().all(|(_, t)| t.is_empty()) {
        return Err("Cannot export empty geometry to STEP".to_string());
    }

    let mut s = String::with_capacity(64 * 1024);
    let mut next_id: usize = 1;
    let mut id_gen = || {
        let id = next_id;
        next_id += 1;
        id
    };

    s.push_str("ISO-10303-21;\n");
    s.push_str("HEADER;\n");
    let _ = writeln!(
        s,
        "FILE_DESCRIPTION(('{}'),'2;1');",
        description.replace('\'', "")
    );
    let _ = writeln!(
        s,
        "FILE_NAME('{}','{}',('solid-engine'),('Solid Studio'),'solid-deliver 3.0.0','solid-engine','');",
        part_name.replace('\'', ""), solid_geometry::timestamp::now_utc()
    );
    s.push_str("FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }'));\n");
    s.push_str("ENDSEC;\n");
    s.push_str("DATA;\n");

    let app_ctx = id_gen();
    let _ = writeln!(s, "#{}=APPLICATION_CONTEXT('managed model based 3d engineering');", app_ctx);
    let app_proto = id_gen();
    let _ = writeln!(
        s,
        "#{}=APPLICATION_PROTOCOL_DEFINITION('international standard','ap242_managed_model_based_3d_engineering',2014,#{});",
        app_proto, app_ctx
    );
    let prod_ctx = id_gen();
    let _ = writeln!(s, "#{}=PRODUCT_CONTEXT('',#{},'mechanical');", prod_ctx, app_ctx);
    let prod = id_gen();
    let _ = writeln!(
        s,
        "#{}=PRODUCT('{}','{}','',(#{}));",
        prod,
        part_name.replace('\'', ""),
        description.replace('\'', ""),
        prod_ctx
    );
    let prod_form = id_gen();
    let _ = writeln!(s, "#{}=PRODUCT_DEFINITION_FORMATION('1','',#{});", prod_form, prod);
    let prod_def_ctx = id_gen();
    let _ = writeln!(
        s,
        "#{}=PRODUCT_DEFINITION_CONTEXT('part definition',#{},'design');",
        prod_def_ctx, app_ctx
    );
    let prod_def = id_gen();
    let _ = writeln!(
        s,
        "#{}=PRODUCT_DEFINITION('design','',#{},#{});",
        prod_def, prod_form, prod_def_ctx
    );
    let prod_shape = id_gen();
    let _ = writeln!(s, "#{}=PRODUCT_DEFINITION_SHAPE('','',#{});", prod_shape, prod_def);

    let len_unit = id_gen();
    let _ = writeln!(s, "#{}=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));", len_unit);
    let ang_unit = id_gen();
    let _ = writeln!(s, "#{}=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));", ang_unit);
    let solid_ang = id_gen();
    let _ = writeln!(s, "#{}=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());", solid_ang);
    let unc = id_gen();
    let _ = writeln!(
        s,
        "#{}=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.005),#{},'distance_accuracy_value','CONFIDENCE');",
        unc, len_unit
    );
    let geom_ctx = id_gen();
    let _ = writeln!(
        s,
        "#{}=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{}))GLOBAL_UNIT_ASSIGNED_CONTEXT((#{},#{},#{}))REPRESENTATION_CONTEXT('{}','3D'));",
        geom_ctx,
        unc,
        len_unit,
        ang_unit,
        solid_ang,
        part_name.replace('\'', "")
    );

    let mut brep_ids = Vec::with_capacity(solids.len());

    for (solid_name, tris) in solids {
        if tris.is_empty() {
            continue;
        }
        type VertexKey = [u64; 3];
        type VertEntry = (usize, usize, [f64; 3]);
        // Keep distinct vertices and enough digits to round-trip the approved mesh.
        let mut vert_map: HashMap<VertexKey, VertEntry> =
            HashMap::with_capacity(tris.len());
        let mut tri_verts: Vec<[usize; 3]> = Vec::with_capacity(tris.len());
        let mut ordered_verts: Vec<(usize, usize, [f64; 3])> = Vec::new();

        for tri in tris {
            let mut idx = [0usize; 3];
            for (k, p) in tri.iter().enumerate() {
                if !p.iter().all(|v| v.is_finite()) {
                    return Err(format!("Non-finite STEP vertex in {solid_name}"));
                }
                let key = p.map(|v| if v == 0. {0} else {v.to_bits()});
                let vi = if let Some(&(v_idx, _, _)) = vert_map.get(&key) {
                    v_idx
                } else {
                    let cp_id = id_gen();
                    let vp_id = id_gen();
                    let _ = writeln!(
                        s,
                        "#{}=CARTESIAN_POINT('',({:.16E},{:.16E},{:.16E}));",
                        cp_id, p[0], p[1], p[2]
                    );
                    let _ = writeln!(s, "#{}=VERTEX_POINT('',#{});", vp_id, cp_id);
                    let v_idx = ordered_verts.len();
                    ordered_verts.push((cp_id, vp_id, *p));
                    vert_map.insert(key, (v_idx, vp_id, *p));
                    v_idx
                };
                idx[k] = vi;
            }
            if idx[0] == idx[1] || idx[1] == idx[2] || idx[2] == idx[0] {
                return Err(format!("Repeated STEP triangle vertex in {solid_name}"));
            }
            tri_verts.push(idx);
        }

        // Deduplicate directed/undirected edges cleanly
        let mut edge_map: HashMap<(usize, usize), usize> = HashMap::with_capacity(tri_verts.len() * 2);
        let mut face_ids: Vec<usize> = Vec::with_capacity(tri_verts.len());

        for &[i0, i1, i2] in &tri_verts {
            let p0 = ordered_verts[i0].2;
            let p1 = ordered_verts[i1].2;
            let p2 = ordered_verts[i2].2;
            let u = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
            let v = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            let nlen = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let ulen = (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt();
            if !nlen.is_finite() || !ulen.is_finite() || nlen == 0. || ulen == 0. {
                return Err(format!("Invalid STEP face in {solid_name}"));
            }
            let nn = [n[0] / nlen, n[1] / nlen, n[2] / nlen];
            let refd = [u[0] / ulen, u[1] / ulen, u[2] / ulen];

            let mut oe_ids = [0usize; 3];
            let pairs = [(i0, i1), (i1, i2), (i2, i0)];
            for (ei, &(a, b)) in pairs.iter().enumerate() {
                let (key, sense) = if a < b { ((a, b), true) } else { ((b, a), false) };
                let ec_id = if let Some(&existing) = edge_map.get(&key) {
                    existing
                } else {
                    let pa = ordered_verts[key.0].2;
                    let pb = ordered_verts[key.1].2;
                    let dv = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
                    let dlen = (dv[0] * dv[0] + dv[1] * dv[1] + dv[2] * dv[2]).sqrt();
                    let dir_id = id_gen();
                    let vec_id = id_gen();
                    let line_id = id_gen();
                    let ec = id_gen();
                    let _ = writeln!(
                        s,
                        "#{}=DIRECTION('',({:.16E},{:.16E},{:.16E}));",
                        dir_id,
                        dv[0] / dlen,
                        dv[1] / dlen,
                        dv[2] / dlen
                    );
                    let _ = writeln!(s, "#{}=VECTOR('',#{},{:.16E});", vec_id, dir_id, dlen);
                    let _ = writeln!(s, "#{}=LINE('',#{},#{});", line_id, ordered_verts[key.0].0, vec_id);
                    let _ = writeln!(
                        s,
                        "#{}=EDGE_CURVE('',#{},#{},#{},.T.);",
                        ec, ordered_verts[key.0].1, ordered_verts[key.1].1, line_id
                    );
                    edge_map.insert(key, ec);
                    ec
                };
                let oe_id = id_gen();
                let _ = writeln!(
                    s,
                    "#{}=ORIENTED_EDGE('',*,*,#{},{});",
                    oe_id,
                    ec_id,
                    if sense { ".T." } else { ".F." }
                );
                oe_ids[ei] = oe_id;
            }

            let loop_id = id_gen();
            let _ = writeln!(
                s,
                "#{}=EDGE_LOOP('',(#{},#{},#{}));",
                loop_id, oe_ids[0], oe_ids[1], oe_ids[2]
            );
            let bound_id = id_gen();
            let _ = writeln!(s, "#{}=FACE_OUTER_BOUND('',#{},.T.);", bound_id, loop_id);
            let nd_id = id_gen();
            let _ = writeln!(
                s,
                "#{}=DIRECTION('',({:.16E},{:.16E},{:.16E}));",
                nd_id, nn[0], nn[1], nn[2]
            );
            let rd_id = id_gen();
            let _ = writeln!(
                s,
                "#{}=DIRECTION('',({:.16E},{:.16E},{:.16E}));",
                rd_id, refd[0], refd[1], refd[2]
            );
            let ax_id = id_gen();
            let _ = writeln!(
                s,
                "#{}=AXIS2_PLACEMENT_3D('',#{},#{},#{});",
                ax_id, ordered_verts[i0].0, nd_id, rd_id
            );
            let plane_id = id_gen();
            let _ = writeln!(s, "#{}=PLANE('',#{});", plane_id, ax_id);
            let face_id = id_gen();
            let _ = writeln!(
                s,
                "#{}=ADVANCED_FACE('',(#{}),#{},.T.);",
                face_id, bound_id, plane_id
            );
            face_ids.push(face_id);
        }

        let shell_id = id_gen();
        let face_list: Vec<String> = face_ids.iter().map(|f| format!("#{}", f)).collect();
        let _ = writeln!(s, "#{}=CLOSED_SHELL('',({}));", shell_id, face_list.join(","));
        let brep_id = id_gen();
        let _ = writeln!(
            s,
            "#{}=MANIFOLD_SOLID_BREP('{}',#{});",
            brep_id,
            solid_name.replace('\'', ""),
            shell_id
        );
        brep_ids.push(brep_id);
    }

    let orig_pt = id_gen();
    let _ = writeln!(s, "#{}=CARTESIAN_POINT('',(0.0,0.0,0.0));", orig_pt);
    let z_dir = id_gen();
    let _ = writeln!(s, "#{}=DIRECTION('',(0.0,0.0,1.0));", z_dir);
    let x_dir = id_gen();
    let _ = writeln!(s, "#{}=DIRECTION('',(1.0,0.0,0.0));", x_dir);
    let world_ax = id_gen();
    let _ = writeln!(
        s,
        "#{}=AXIS2_PLACEMENT_3D('',#{},#{},#{});",
        world_ax, orig_pt, z_dir, x_dir
    );
    let mut rep_items = vec![format!("#{}", world_ax)];
    for b in &brep_ids {
        rep_items.push(format!("#{}", b));
    }
    let shape_rep = id_gen();
    let _ = writeln!(
        s,
        "#{}=ADVANCED_BREP_SHAPE_REPRESENTATION('{}',({}),#{});",
        shape_rep,
        part_name.replace('\'', ""),
        rep_items.join(","),
        geom_ctx
    );
    let sdr = id_gen();
    let _ = writeln!(
        s,
        "#{}=SHAPE_DEFINITION_REPRESENTATION(#{},#{});",
        sdr, prod_shape, shape_rep
    );
    s.push_str("ENDSEC;\nEND-ISO-10303-21;\n");
    std::fs::write(out_path, s.as_bytes()).map_err(|e| e.to_string())
}

/// Generate a valid ISO-10303-21 STEP AP242 (`AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF`)
/// file containing complete closed B-Rep `MANIFOLD_SOLID_BREP` solids with real `CLOSED_SHELL`,
/// `ADVANCED_FACE`, `EDGE_LOOP`, `EDGE_CURVE`, `VERTEX_POINT`, `CARTESIAN_POINT`, and `PLANE`.
pub fn write_step_ap242(
    out_path: &Path,
    part_name: &str,
    description: &str,
    solids: &[StepBoxSolid],
) -> Result<(), String> {
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let mut s = String::with_capacity(32 * 1024);
    let mut next_id: usize = 1;
    let mut id_gen = || {
        let id = next_id;
        next_id += 1;
        id
    };

    s.push_str("ISO-10303-21;\n");
    s.push_str("HEADER;\n");
    let _ = writeln!(
        s,
        "FILE_DESCRIPTION(('{}'),'2;1');",
        description.replace('\'', "")
    );
    let _ = writeln!(
        s,
        "FILE_NAME('{}','{}',('solid-engine'),('Solid Studio'),'solid-deliver 3.0.0','solid-engine','');",
        part_name.replace('\'', ""), solid_geometry::timestamp::now_utc()
    );
    s.push_str("FILE_SCHEMA(('AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }'));\n");
    s.push_str("ENDSEC;\n");
    s.push_str("DATA;\n");

    let app_ctx = id_gen();
    let _ = writeln!(s, "#{}=APPLICATION_CONTEXT('managed model based 3d engineering');", app_ctx);
    let app_proto = id_gen();
    let _ = writeln!(
        s,
        "#{}=APPLICATION_PROTOCOL_DEFINITION('international standard','ap242_managed_model_based_3d_engineering',2014,#{});",
        app_proto, app_ctx
    );
    let prod_ctx = id_gen();
    let _ = writeln!(s, "#{}=PRODUCT_CONTEXT('',#{},'mechanical');", prod_ctx, app_ctx);
    let prod = id_gen();
    let _ = writeln!(
        s,
        "#{}=PRODUCT('{}','{}','',(#{}));",
        prod,
        part_name.replace('\'', ""),
        description.replace('\'', ""),
        prod_ctx
    );
    let prod_form = id_gen();
    let _ = writeln!(s, "#{}=PRODUCT_DEFINITION_FORMATION('1','',#{});", prod_form, prod);
    let prod_def_ctx = id_gen();
    let _ = writeln!(
        s,
        "#{}=PRODUCT_DEFINITION_CONTEXT('part definition',#{},'design');",
        prod_def_ctx, app_ctx
    );
    let prod_def = id_gen();
    let _ = writeln!(
        s,
        "#{}=PRODUCT_DEFINITION('design','',#{},#{});",
        prod_def, prod_form, prod_def_ctx
    );
    let prod_shape = id_gen();
    let _ = writeln!(s, "#{}=PRODUCT_DEFINITION_SHAPE('','',#{});", prod_shape, prod_def);

    let len_unit = id_gen();
    let _ = writeln!(s, "#{}=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));", len_unit);
    let ang_unit = id_gen();
    let _ = writeln!(s, "#{}=(NAMED_UNIT(*)PLANE_ANGLE_UNIT()SI_UNIT($,.RADIAN.));", ang_unit);
    let solid_ang = id_gen();
    let _ = writeln!(s, "#{}=(NAMED_UNIT(*)SI_UNIT($,.STERADIAN.)SOLID_ANGLE_UNIT());", solid_ang);
    let unc = id_gen();
    let _ = writeln!(
        s,
        "#{}=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.01),#{},'distance_accuracy_value','CONFIDENCE');",
        unc, len_unit
    );
    let geom_ctx = id_gen();
    let _ = writeln!(
        s,
        "#{}=(GEOMETRIC_REPRESENTATION_CONTEXT(3)GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#{}))GLOBAL_UNIT_ASSIGNED_CONTEXT((#{},#{},#{}))REPRESENTATION_CONTEXT('{}','3D'));",
        geom_ctx,
        unc,
        len_unit,
        ang_unit,
        solid_ang,
        part_name.replace('\'', "")
    );

    let mut brep_ids = Vec::with_capacity(solids.len());

    // 12 edges of a rectangular prism
    let edge_pairs: [(usize, usize); 12] = [
        (0, 1), (1, 2), (2, 3), (3, 0), // bottom loop: 0..3
        (4, 5), (5, 6), (6, 7), (7, 4), // top loop:    4..7
        (0, 4), (1, 5), (2, 6), (3, 7), // pillars:     8..11
    ];

    // 6 faces: (origin_corner, normal, ref_dir, [(edge_idx, sense); 4])
    type FaceDef = (usize, [f64; 3], [f64; 3], [(usize, bool); 4]);
    let face_defs: [FaceDef; 6] = [
        (0, [0.0, 0.0, -1.0], [1.0, 0.0, 0.0], [(3, false), (2, false), (1, false), (0, false)]),
        (4, [0.0, 0.0, 1.0],  [1.0, 0.0, 0.0], [(4, true), (5, true), (6, true), (7, true)]),
        (0, [0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [(0, true), (9, true), (4, false), (8, false)]),
        (3, [0.0, 1.0, 0.0],  [-1.0, 0.0, 0.0], [(2, true), (11, true), (6, false), (10, false)]),
        (0, [-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [(3, true), (8, true), (7, false), (11, false)]),
        (1, [1.0, 0.0, 0.0],  [0.0, 1.0, 0.0],  [(1, true), (10, true), (5, false), (9, false)]),
    ];

    for solid in solids {
        let [ox, oy, oz] = solid.origin;
        let [dx, dy, dz] = solid.dims_mm;
        let corners = [
            [ox, oy, oz],
            [ox + dx, oy, oz],
            [ox + dx, oy + dy, oz],
            [ox, oy + dy, oz],
            [ox, oy, oz + dz],
            [ox + dx, oy, oz + dz],
            [ox + dx, oy + dy, oz + dz],
            [ox, oy + dy, oz + dz],
        ];

        let mut pt_ids = [0usize; 8];
        let mut vx_ids = [0usize; 8];
        for i in 0..8 {
            pt_ids[i] = id_gen();
            let _ = writeln!(
                s,
                "#{}=CARTESIAN_POINT('',({:.4},{:.4},{:.4}));",
                pt_ids[i], corners[i][0], corners[i][1], corners[i][2]
            );
            vx_ids[i] = id_gen();
            let _ = writeln!(s, "#{}=VERTEX_POINT('',#{});", vx_ids[i], pt_ids[i]);
        }

        let mut ec_ids = [0usize; 12];
        for (ei, &(u, v)) in edge_pairs.iter().enumerate() {
            let dv = [
                corners[v][0] - corners[u][0],
                corners[v][1] - corners[u][1],
                corners[v][2] - corners[u][2],
            ];
            let len = (dv[0] * dv[0] + dv[1] * dv[1] + dv[2] * dv[2]).sqrt().max(1e-9);
            let dir_id = id_gen();
            let _ = writeln!(
                s,
                "#{}=DIRECTION('',({:.6},{:.6},{:.6}));",
                dir_id,
                dv[0] / len,
                dv[1] / len,
                dv[2] / len
            );
            let vec_id = id_gen();
            let _ = writeln!(s, "#{}=VECTOR('',#{},1.0);", vec_id, dir_id);
            let line_id = id_gen();
            let _ = writeln!(s, "#{}=LINE('',#{},#{});", line_id, pt_ids[u], vec_id);
            ec_ids[ei] = id_gen();
            let _ = writeln!(
                s,
                "#{}=EDGE_CURVE('',#{},#{},#{},.T.);",
                ec_ids[ei], vx_ids[u], vx_ids[v], line_id
            );
        }

        let mut face_ids = Vec::with_capacity(6);
        for &(orig_c, norm, ref_d, loop_edges) in &face_defs {
            let mut oe_ids = Vec::with_capacity(4);
            for (ei, sense) in loop_edges {
                let oe = id_gen();
                let flag = if sense { ".T." } else { ".F." };
                let _ = writeln!(s, "#{}=ORIENTED_EDGE('',*,*,#{},{});", oe, ec_ids[ei], flag);
                oe_ids.push(oe);
            }
            let eloop = id_gen();
            let _ = writeln!(
                s,
                "#{}=EDGE_LOOP('',(#{},#{},#{},#{}));",
                eloop, oe_ids[0], oe_ids[1], oe_ids[2], oe_ids[3]
            );
            let fob = id_gen();
            let _ = writeln!(s, "#{}=FACE_OUTER_BOUND('',#{},.T.);", fob, eloop);

            let n_id = id_gen();
            let _ = writeln!(
                s,
                "#{}=DIRECTION('',({:.6},{:.6},{:.6}));",
                n_id, norm[0], norm[1], norm[2]
            );
            let r_id = id_gen();
            let _ = writeln!(
                s,
                "#{}=DIRECTION('',({:.6},{:.6},{:.6}));",
                r_id, ref_d[0], ref_d[1], ref_d[2]
            );
            let ax_id = id_gen();
            let _ = writeln!(
                s,
                "#{}=AXIS2_PLACEMENT_3D('',#{},#{},#{});",
                ax_id, pt_ids[orig_c], n_id, r_id
            );
            let plane_id = id_gen();
            let _ = writeln!(s, "#{}=PLANE('',#{});", plane_id, ax_id);
            let face_id = id_gen();
            let _ = writeln!(
                s,
                "#{}=ADVANCED_FACE('',(#{}),#{},.T.);",
                face_id, fob, plane_id
            );
            face_ids.push(face_id);
        }

        let shell_id = id_gen();
        let faces_str: Vec<String> = face_ids.iter().map(|id| format!("#{}", id)).collect();
        let _ = writeln!(
            s,
            "#{}=CLOSED_SHELL('',({}));",
            shell_id,
            faces_str.join(",")
        );
        let brep_id = id_gen();
        let _ = writeln!(
            s,
            "#{}=MANIFOLD_SOLID_BREP('{}',#{});",
            brep_id,
            solid.name.replace('\'', ""),
            shell_id
        );
        brep_ids.push(brep_id);
    }

    let brep_list: Vec<String> = brep_ids.iter().map(|id| format!("#{}", id)).collect();
    let abrep = id_gen();
    let _ = writeln!(
        s,
        "#{}=ADVANCED_BREP_SHAPE_REPRESENTATION('{}',({}),#{});",
        abrep,
        part_name.replace('\'', ""),
        brep_list.join(","),
        geom_ctx
    );
    let sdr = id_gen();
    let _ = writeln!(
        s,
        "#{}=SHAPE_DEFINITION_REPRESENTATION(#{},#{});",
        sdr, prod_shape, abrep
    );
    s.push_str("ENDSEC;\n");
    s.push_str("END-ISO-10303-21;\n");

    std::fs::write(out_path, s).map_err(|e| e.to_string())
}
