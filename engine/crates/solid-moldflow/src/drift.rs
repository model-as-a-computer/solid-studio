//! Conservative assembly displacement screen. Add absolute independent member
//! deflections along a possible load path and combine independent dimensional
//! tolerances in quadrature. This is not a joint stiffness or backlash model.
use super::process_tolerance_3sigma_and_warp_mm;
use crate::{
    mechanics::{Programs, Spec},
    structural_fea::solve_member,
};
use solid_domain::{AssemblyGraph, ProcessKind};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

pub type Measures = BTreeMap<String, f64>;

pub fn solve(asm: &AssemblyGraph, programs: Option<&Programs>, load: f64) -> Result<Measures, String> {
    let mut measured = Measures::new();
    if asm.parts.len() < 2 {
        return Ok(measured);
    }
    let manufactured = asm.parts.iter().filter(|p| !p.metrics.is_tiny_hardware);
    if programs.is_some_and(|map| {
        map.len() != manufactured.clone().count()
            || manufactured.clone().any(|p| !map.contains_key(&p.part_id))
    }) {
        return Err("Movement study needs the load cases for this assembly".into());
    }
    let defaults = Spec::default();
    for part in manufactured {
        if !part.metrics.is_watertight || part.assigned_process == ProcessKind::StandardHardware {
            continue;
        }
        if load == 0. {
            measured.insert(part.part_id.clone(), 0.);
            continue;
        }
        let case = programs.and_then(|p| p.get(&part.part_id)).unwrap_or(&defaults);
        if let Ok(r) = solve_member(
            Path::new(&part.meshbin_path),
            &part.part_id,
            part.assigned_process,
            case,
            load * 9.81,
            2.,
        ) {
            if r.max_disp_mm.is_finite() && r.max_disp_mm >= 0. {
                measured.insert(part.part_id.clone(), r.max_disp_mm);
            }
        }
    }
    Ok(measured)
}

pub(super) struct Screen {
    pub value: Option<f64>,
    pub missing: Vec<String>,
    pub scope: &'static str,
    pub path: Vec<String>,
}

pub(super) fn screen(g: &AssemblyGraph, measured: &Measures) -> Screen {
    let p = &g.parts;
    let mut result = Screen {
        value: None,
        missing: vec![],
        scope: "not_applicable",
        path: vec![],
    };
    if p.len() < 2 {
        return result;
    }
    let ids = p
        .iter()
        .enumerate()
        .map(|(i, q)| (q.part_id.as_str(), i))
        .collect::<HashMap<_, _>>();
    let mut values = Vec::new();
    for member in p {
        let span = member.metrics.bbox_size_mm.into_iter().fold(0.0_f32, f32::max) as f64;
        let (tol, _) = process_tolerance_3sigma_and_warp_mm(member.assigned_process, span);
        let elastic = if member.metrics.is_tiny_hardware {
            0.
        } else {
            let value = measured
                .get(&member.part_id)
                .copied()
                .filter(|x| x.is_finite() && *x >= 0.);
            if value.is_none() {
                result.missing.push(member.part_id.clone());
            }
            value.unwrap_or_default()
        };
        values.push((tol * tol, elastic));
    }
    if !result.missing.is_empty() {
        result.scope = "incomplete_member_studies";
        return result;
    }
    let mut paths = Vec::new();
    // Only take branch maxima for a real, complete parent tree. With no
    // unique tree, screen all components together in series.
    let mut tree = p.iter().filter(|q| q.parent_id.is_none()).count() == 1 && ids.len() == p.len();
    if tree {
        let parents = p
            .iter()
            .filter_map(|q| q.parent_id.as_deref())
            .collect::<HashSet<_>>();
        let mut seen = HashSet::new();
        for (i, _) in p
            .iter()
            .enumerate()
            .filter(|(_, q)| !parents.contains(q.part_id.as_str()))
        {
            let mut chain = Vec::new();
            let mut next = Some(i);
            while let Some(n) = next {
                if chain.contains(&n) {
                    tree = false;
                    break;
                }
                chain.push(n);
                seen.insert(n);
                next = p[n].parent_id.as_deref().and_then(|k| ids.get(k)).copied();
                if next.is_none() && p[n].parent_id.is_some() {
                    tree = false;
                    break;
                }
            }
            chain.reverse();
            paths.push(chain);
        }
        tree &= seen.len() == p.len();
    }
    if !tree {
        paths = vec![(0..p.len()).collect()];
    }
    result.scope = if tree {
        "parent_chain_member_fea_and_rss"
    } else {
        "serial_member_fea_and_rss"
    };
    for path in paths {
        let mut variance = 0.0_f64;
        let mut displacement = 0.;
        for &i in &path {
            variance += values[i].0;
            displacement += values[i].1;
        }
        let estimate = variance.sqrt() + displacement;
        if result.value.is_none_or(|x| x < estimate) {
            result.value = Some(estimate);
            result.path = path.into_iter().map(|i| p[i].part_id.clone()).collect();
        }
    }
    result
}
