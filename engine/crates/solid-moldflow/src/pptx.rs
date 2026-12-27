//! Inspect PTC Creo Mold Analysis reports inside the user's workspace.
//! The process settings are text. Contour scales live in pictures and
//! must be read independently, through the slide's own relationship.
mod legend;

use sha2::{Digest, Sha256};
use solid_domain::{FactoryChartReading, FactoryMoldflowIssue, FactoryPptxReport};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Cursor, Read},
    path::Path,
};
use xml::{reader::XmlEvent as Event, EventReader as Reader};
use zip::ZipArchive;

type Deck<'a> = ZipArchive<Cursor<&'a [u8]>>;
const MAX_DECK: u64 = 128 * 1024 * 1024;
const MAX_XML: u64 = 2 * 1024 * 1024;
const MAX_PNG: u64 = 8 * 1024 * 1024;

fn bounded(input: impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    input
        .take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > limit {
        return Err("Report exceeds the supported input size".into());
    }
    Ok(data)
}

#[derive(Default)]
struct Slide {
    text: Vec<String>,
    embeds: Vec<String>,
}

fn slide(xml: &[u8]) -> Result<Slide, String> {
    let mut s = Slide::default();
    let mut run = None;
    for event in Reader::new(xml) {
        match event.map_err(|e| e.to_string())? {
            Event::StartElement { name, .. } if name.local_name == "t" => run = Some(String::new()),
            Event::Characters(t) | Event::CData(t) => {
                if let Some(current) = run.as_mut() {
                    current.push_str(&t)
                }
            }
            Event::EndElement { name } if name.local_name == "t" => {
                let t = run.take().unwrap_or_default();
                if !t.trim().is_empty() {
                    s.text.push(t.trim().to_owned())
                }
            }
            Event::StartElement { name, attributes, .. } if name.local_name == "blip" => {
                for a in attributes {
                    if a.name.local_name == "embed" {
                        s.embeds.push(a.value)
                    }
                }
            }
            _ => {}
        }
    }
    Ok(s)
}

fn media(xml: &[u8], id: &str) -> Option<String> {
    let mut path = None;
    for e in Reader::new(xml) {
        let Event::StartElement { name, attributes, .. } = e.ok()? else {
            continue;
        };
        if name.local_name != "Relationship" {
            continue;
        }
        let attr = |k: &str| {
            attributes
                .iter()
                .find(|a| a.name.local_name == k)
                .map(|a| a.value.as_str())
        };
        if attr("Id") != Some(id) {
            continue;
        }
        if path.is_some()
            || attr("TargetMode").is_some_and(|m| m != "Internal")
            || !attr("Type")?.ends_with("/image")
        {
            return None;
        }
        let file = attr("Target")?.strip_prefix("../media/")?;
        if !file.ends_with(".png") || file.contains(['/', '\\']) {
            return None;
        }
        path = Some(format!("ppt/media/{file}"));
    }
    path
}

fn reading(
    deck: &mut Deck<'_>,
    slides: &BTreeMap<u32, Slide>,
    legend: &legend::Legend,
) -> Option<FactoryChartReading> {
    let mut candidates = slides
        .iter()
        .filter(|(_, s)| s.text.iter().any(|t| t.eq_ignore_ascii_case(legend.title)));
    let (&n, s) = candidates.next()?;
    // Ambiguous slides and unknown templates leave this measurement absent.
    if candidates.next().is_some() || s.embeds.len() != 1 {
        return None;
    }
    let rel = bounded(
        deck.by_name(&format!("ppt/slides/_rels/slide{n}.xml.rels"))
            .ok()?,
        MAX_XML,
    )
    .ok()?;
    let media_path = media(&rel, &s.embeds[0])?;
    let png = bounded(deck.by_name(&media_path).ok()?, MAX_PNG).ok()?;
    let (label, upper_limit) = legend::read(&png, legend)?;
    Some(FactoryChartReading {
        key: legend.key.into(),
        unit: legend.unit.into(),
        label,
        upper_limit,
        slide_number: n,
        media_path,
        media_sha256: format!("{:x}", Sha256::digest(&png)),
        scale_kind: if legend.axis { "axis_upper" } else { "legend_upper" }.into(),
    })
}

fn value_after<'a>(s: &'a [String], key: &str) -> Result<&'a str, String> {
    let mut matched = s
        .windows(2)
        .filter(|w| w[0].trim_end_matches(':').eq_ignore_ascii_case(key));
    let v = matched
        .next()
        .ok_or_else(|| format!("Missing factory table entry for {key}"))?;
    if matched.next().is_some() {
        return Err(format!("Ambiguous factory entry for {key}"));
    }
    Ok(v[1].as_str())
}

fn amount(s: &str, unit: &str) -> Result<f64, String> {
    let v = s
        .trim()
        .parse::<f64>()
        .map_err(|_| format!("Invalid number for {unit}"))?;
    if v.is_finite() {
        Ok(v)
    } else {
        Err(format!("Invalid {unit} value"))
    }
}
fn quantity<'a>(s: &'a str, unit: &str) -> Result<&'a str, String> {
    let s = s.trim();
    if let Some(prefix) = s.len().checked_sub(unit.len()).and_then(|i| s.get(..i)) {
        if s[prefix.len()..].eq_ignore_ascii_case(unit) {
            return Ok(prefix.trim());
        }
    }
    Err(format!("Missing or wrong {unit} unit"))
}
fn parse_dims_mm(s: &str) -> Result<[f64; 3], String> {
    let values = quantity(s, "mm")?
        .split(['x', 'X', '×'])
        .map(|v| amount(v, "mm"))
        .collect::<Result<Vec<_>, _>>()?;
    if values.len() != 3 || values.iter().any(|&v| v <= 0.) {
        return Err("Invalid part dimensions".into());
    }
    Ok([values[0], values[1], values[2]])
}
fn parse_range_c(s: &str) -> Result<[f64; 2], String> {
    let (a, b) = quantity(s, "°C")?
        .split_once('~')
        .ok_or("Invalid temperature range")?;
    let r = [amount(a, "°C")?, amount(b, "°C")?];
    if r[0] > r[1] {
        return Err("Reversed temperature range".into());
    }
    Ok(r)
}

pub fn parse_factory_moldflow_pptx(path: &Path) -> Result<FactoryPptxReport, String> {
    let input = File::open(path).map_err(|e| format!("Cannot read factory report: {e}"))?;
    if !input.metadata().is_ok_and(|m| m.is_file() && m.len() <= MAX_DECK) {
        return Err("Unsupported factory report input".into());
    }
    let bytes = bounded(input, MAX_DECK)?;
    parse(path, &bytes)
}

fn parse(path: &Path, bytes: &[u8]) -> Result<FactoryPptxReport, String> {
    let mut deck = ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("Invalid factory report: {e}"))?;
    if deck.len() > 8192 {
        return Err("Too many report entries".into());
    }
    let mut slides = BTreeMap::new();
    let mut budget = 32 * 1024 * 1024;
    let mut embedded_media_count = 0;
    for i in 0..deck.len() {
        let item = deck.by_index(i).map_err(|e| e.to_string())?;
        let name = item.name();
        if name.starts_with("ppt/media/") && !item.is_dir() {
            embedded_media_count += 1;
            continue;
        }
        let Some(n) = name
            .strip_prefix("ppt/slides/slide")
            .and_then(|x| x.strip_suffix(".xml"))
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let xml = bounded(item, MAX_XML.min(budget))?;
        budget -= xml.len() as u64;
        if slides.insert(n, slide(&xml)?).is_some() {
            return Err(format!("Duplicate slide {n}"));
        }
    }
    let cover = &slides.get(&1).ok_or("Missing report cover")?.text;
    let table = |label: &str| -> Result<&[String], String> {
        let mut candidates = slides
            .values()
            .filter(|s| s.text.iter().any(|t| t.eq_ignore_ascii_case(label)));
        let entry = candidates
            .next()
            .ok_or_else(|| format!("Missing table for {label}"))?;
        if candidates.next().is_some() {
            return Err(format!("Multiple tables for {label}"));
        }
        Ok(&entry.text)
    };
    let mesh = table("Part dimension")?;
    let material = table("Grade name")?;
    let settings = table("Filling time")?;
    let count = |key: &str| {
        value_after(mesh, key)?
            .replace(',', "")
            .parse::<usize>()
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| format!("Invalid factory {key}"))
    };
    let temp = |entry: &[String], key: &str| amount(quantity(value_after(entry, key)?, "°C")?, "°C");
    let process = |key: &str, unit: &str| -> Result<f64, String> {
        let n = amount(quantity(value_after(settings, key)?, unit)?, unit)?;
        if n < 0. || (n == 0. && key != "Packing time") {
            return Err(format!("Invalid {key}"));
        }
        Ok(n)
    };
    let mut advisor_issues = Vec::new();
    let mut conclusion = String::new();
    for (&num, s) in &slides {
        if let Some(kind) = s.text.iter().find_map(|t| t.strip_prefix("Result Advisor – ")) {
            if let Ok(problem) = value_after(&s.text, "Problem Description") {
                let solutions = s
                    .text
                    .iter()
                    .position(|t| t.eq_ignore_ascii_case("Solution:"))
                    .map_or_else(Vec::new, |i| s.text[i + 1..].to_vec());
                advisor_issues.push(FactoryMoldflowIssue {
                    kind: kind.into(),
                    slide_number: num,
                    problem_description: problem.into(),
                    advisor_solutions: solutions,
                });
            }
        }
        if s.text.iter().any(|t| {
            t.to_ascii_lowercase()
                .contains("can be completed by the report author")
        }) {
            conclusion = s.text.join(" | ");
        }
    }
    let chart_readings = legend::LEGENDS
        .iter()
        .filter_map(|l| reading(&mut deck, &slides, l))
        .collect::<Vec<_>>();
    let upper = |key: &str| {
        chart_readings
            .iter()
            .find(|v| v.key == key)
            .map(|v| v.upper_limit)
    };
    Ok(FactoryPptxReport {
        path: path.display().to_string(),
        sha256: format!("{:x}", Sha256::digest(bytes)),
        slide_count: slides.len(),
        embedded_media_count,
        report_title: cover.first().ok_or("Missing report title")?.clone(),
        report_city: cover.get(1).cloned().unwrap_or_default(),
        report_date: cover.get(2).cloned().unwrap_or_default(),
        part_dims_mm: parse_dims_mm(value_after(mesh, "Part dimension")?)?,
        element_count: count("Number of elements")?,
        node_count: count("Number of nodes")?,
        polymer_type: value_after(material, "type")
            .or_else(|_| value_after(material, "polymer type"))?
            .into(),
        grade_name: value_after(material, "Grade name")?.into(),
        producer: value_after(material, "Producer")?.into(),
        mfi_spec: value_after(material, "Melt flow index")?.into(),
        melt_temp_range_c: parse_range_c(value_after(material, "Melt temperature range")?)?,
        mold_temp_range_c: parse_range_c(value_after(material, "Mold temperature range")?)?,
        eject_temp_c: temp(material, "Ejection temperature")?,
        freeze_temp_c: temp(material, "Freeze temperature")?,
        filling_time_s: process("Filling time", "sec")?,
        packing_time_s: process("Packing time", "sec")?,
        melt_temp_c: temp(settings, "Melt temperature")?,
        mold_temp_c: temp(settings, "Mold temperature")?,
        max_machine_pressure_mpa: process("machine pressure", "MPa")
            .or_else(|_| process("maximum machine pressure", "MPa"))?,
        max_cavity_pressure_mpa: upper("pressure"),
        max_sprue_pressure_mpa: upper("sprue_pressure"),
        clamping_force_ton: upper("clamp"),
        max_temp_c: upper("temperature"),
        max_shear_rate_s: upper("shear_rate"),
        max_cooling_time_s: upper("cooling"),
        chart_readings,
        advisor_issues,
        blank_conclusion_slide_detected: !conclusion.is_empty(),
        blank_conclusion_text: conclusion,
    })
}
