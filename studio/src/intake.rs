//! Turn explicitly labelled requirements into a reviewable draft. The
//! parser never changes the design and cannot start a job or a calculation.
use super::{Brief, ProcessKind, StudioState, PROCESSES};

const EXAMPLES: &str = "可输入“负载 0.5 kg，锁定所选外形，首批 200 → 5k，仅用 FDM/CNC”。";

pub(super) struct Draft {
    text: String,
    revision: String,
    part: String,
    pub(super) shape: bool,
    pub(super) process: bool,
    fields: Vec<&'static str>,
    numeric: [Option<String>; 5],
    notes: bool,
}

#[derive(Default)]
struct Requirements {
    numeric: [Option<String>; 5],
    pool: Option<Vec<ProcessKind>>,
    shape: bool,
    process: bool,
    notes: bool,
}

const LABELS: [&str; 5] = ["负载", "安全系数", "首批", "放量", "预算"];
const PREFIXES: [&[&str]; 5] = [
    &[
        "额定负载",
        "负载",
        "载荷",
        "承重",
        "承载",
        "payload",
        "load",
        "carry",
    ],
    &["安全系数", "安全倍数", "factor of safety", "safety factor", "fos"],
    &["首批", "首单", "批量", "first batch", "initial batch", "batch"],
    &["放量", "量产", "ramp up", "scale up", "ramp", "scale"],
    &["单台预算", "单件预算", "预算", "unit budget", "budget", "¥", "￥"],
];

fn field_value(i: usize, text: &str) -> Result<String, String> {
    let bad = || format!("请核对{}的数值和单位", LABELS[i]);
    let mut raw = text.trim().trim_start_matches([':', '：', '=']).trim();
    for word in ["为", "到", "至", "to ", "of ", "is "] {
        if let Some(s) = raw.strip_prefix(word) {
            raw = s.trim();
            break;
        }
    }
    if i == 4 {
        raw = raw.trim_start_matches(['¥', '￥']).trim();
    }
    let n = raw
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(raw.len());
    let mut x = raw[..n].parse::<f64>().map_err(|_| bad())?;
    let mut units = raw[n..].trim();
    if i >= 2 {
        if let Some(rest) = units.strip_prefix('k') {
            x *= 1000.;
            units = rest.trim();
        } else if let Some(rest) = units.strip_prefix('万') {
            x *= 10000.;
            units = rest.trim();
        }
    }
    match (i, units) {
        (0, "g" | "克" | "grams") => x /= 1000.,
        (0, "kg" | "千克" | "公斤" | "kgs" | "kilograms") => (),
        (1, "" | "倍" | "×" | "x") => (),
        (2 | 3, "" | "台" | "件" | "套" | "个" | "units" | "pcs" | "pieces") if x.fract() == 0. => (),
        (
            4,
            "" | "元" | "元/件" | "元/台" | "/台" | "/件" | "元每台" | "cny" | "cny/unit" | "/unit"
            | "per unit" | "rmb",
        ) => (),
        _ => return Err(bad()),
    }
    if !x.is_finite()
        || match i {
            0 => !(0.01..=20.).contains(&x),
            1 => !(1.0..=10.).contains(&x),
            2 | 3 => !(1.0..=50000.).contains(&x),
            _ => x <= 0.,
        }
    {
        return Err(bad());
    }
    Ok(x.to_string())
}

fn process_pool(text: &str) -> Result<Vec<ProcessKind>, String> {
    let mut pool = Vec::new();
    let list = text.replace(" and ", "/").replace("和", "/").replace("与", "/");
    for name in list
        .split(['/', '+', '、', ' ', ':', '：', '&', '或'])
        .filter(|s| !s.is_empty())
    {
        let process = match name {
            "fdm" | "熔丝" => ProcessKind::Fdm,
            "sls" | "mjf" | "尼龙烧结" => ProcessKind::SlsMjf,
            "sla" | "msla" | "树脂" => ProcessKind::Sla,
            "cnc" | "机加" | "机加工" => ProcessKind::Cnc,
            "注塑" | "mold" | "molding" => ProcessKind::Mold,
            _ => return Err("请用 / 分隔工艺，如 FDM/CNC/SLS".into()),
        };
        if !pool.contains(&process) {
            pool.push(process);
        }
    }
    if pool.is_empty() {
        return Err("请填写允许的工艺".into());
    }
    pool.sort_by_key(|p| PROCESSES.iter().position(|item| item == p));
    Ok(pool)
}

/// "1,000" is a single number. "1,5 kg" is ambiguous in this field.
/// In particular do not cut the latter at the comma and suggest 1 kg.
fn normalize_numbers(text: &str) -> Result<String, String> {
    let mut clean = String::new();
    for (i, ch) in text.char_indices() {
        if ch == ',' && clean.ends_with(|c: char| c.is_ascii_digit()) {
            let rest = &text[i + 1..];
            let count = rest.bytes().take_while(u8::is_ascii_digit).count();
            if count == 3
                && !clean
                    .rsplit(|c: char| !c.is_ascii_digit() && c != '.')
                    .next()
                    .unwrap_or("")
                    .contains('.')
            {
                continue;
            }
            if count != 0 || rest.trim_start().starts_with(|c: char| c.is_ascii_digit()) {
                return Err("数量有歧义，请用小数点或完整数字".into());
            }
        }
        clean.push(ch);
    }
    Ok(clean)
}

fn parse(request: &str) -> Result<Requirements, String> {
    let text = request.trim().to_ascii_lowercase();
    if text.is_empty() || text.chars().count() > 120 {
        return Err("请输入 1 到 120 字的目标说明".into());
    }
    if crate::state::is_negated_or_question_prompt(&text)
        || text
            .split(|c: char| !c.is_ascii_alphabetic())
            .any(|word| word == "no")
        || [
            "不使用",
            "不采用",
            "不锁",
            "不含",
            "不选",
            "并非",
            "排除",
            "除外",
            "excluding ",
            "except ",
            "avoid ",
        ]
        .iter()
        .any(|n| text.contains(n))
    {
        return Err("疑问或否定条件请手动确认，未提取参数".into());
    }
    let mut out = Requirements::default();
    let text = normalize_numbers(&text)?
        .replace("->", "→")
        .replace(" and then ", ",")
        .replace(" and scale ", ",scale ");
    for piece in text
        .split([',', '，', ';', '；', '。', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let part = piece.trim_end_matches('.');
        if matches!(
            part,
            "锁定所选外形"
                | "保持所选外形"
                | "锁定当前件外形"
                | "lock selected shape"
                | "keep selected shape"
        ) {
            out.shape = true;
            continue;
        }
        if matches!(
            part,
            "锁定所选工艺"
                | "保持所选工艺"
                | "锁定当前件工艺"
                | "lock selected process"
                | "keep selected process"
        ) {
            out.process = true;
            continue;
        }
        if let Some(list) = [
            "仅用",
            "只用",
            "限用",
            "工艺池",
            "仅",
            "use only ",
            "only ",
            "processes ",
            "process pool ",
            "pool ",
        ]
        .iter()
        .find_map(|key| part.strip_prefix(key))
        {
            if out.pool.is_some() {
                return Err("请仅指定一组可用工艺".into());
            }
            out.pool = Some(process_pool(list.trim())?);
            continue;
        }
        let mut identified = false;
        for (i, keys) in PREFIXES.iter().enumerate() {
            if let Some(value) = keys.iter().find_map(|key| part.strip_prefix(key)) {
                if out.numeric[i].is_some() {
                    return Err(format!("{}出现多次，请保留一个数值", LABELS[i]));
                }
                if i == 2 && value.contains('→') {
                    if out.numeric[3].is_some() {
                        return Err("放量出现多次".into());
                    }
                    let (a, b) = value.split_once('→').unwrap();
                    out.numeric[2] = Some(field_value(2, a)?);
                    out.numeric[3] = Some(field_value(3, b)?);
                } else {
                    out.numeric[i] = Some(field_value(i, value)?);
                }
                identified = true;
                break;
            }
        }
        if !identified {
            out.notes = true;
        }
    }
    if !out.shape && !out.process && out.pool.is_none() && out.numeric.iter().all(Option::is_none) {
        return Err("未找到明确参数。请写明负载和单位、首批数量，或写“锁定所选外形”。".into());
    }
    Ok(out)
}

impl Brief {
    pub fn clear_draft(&mut self) {
        self.draft_pool = None;
        self.draft = None;
        self.parse_error.clear();
        self.message.clear();
    }
    pub fn previous_numbers(&self) -> [Option<String>; 5] {
        self.draft.as_ref().map(|q| q.numeric.clone()).unwrap_or_default()
    }
    pub fn draft_hint(&self) -> String {
        if !self.parse_error.is_empty() {
            return self.parse_error.clone();
        }
        if let Some(d) = &self.draft {
            let mut labels = d.fields.clone();
            if d.shape {
                labels.push("所选外形");
            }
            if d.process {
                labels.push("所选工艺");
            }
            if labels.is_empty() {
                return "没有新增锁定，其他描述仅作记录".into();
            }
            let extra = if d.notes {
                "。其他描述仅作记录"
            } else {
                ""
            };
            format!("待确认 · {}{extra}", labels.join("、"))
        } else {
            EXAMPLES.into()
        }
    }
    pub fn draft_locks(&self) -> (bool, bool) {
        self.draft
            .as_ref()
            .map_or((false, false), |d| (d.shape, d.process))
    }
    pub fn cancel_lock(&mut self, shape: bool) -> bool {
        let Some(d) = &mut self.draft else {
            return false;
        };
        std::mem::take(if shape { &mut d.shape } else { &mut d.process })
    }
}

impl StudioState {
    pub fn extract_intent(&mut self, text: &str) -> Result<[Option<String>; 5], String> {
        let req = match parse(text) {
            Ok(v) => v,
            Err(e) => {
                self.brief.parse_error = e.clone();
                return Err(e);
            }
        };
        if (req.shape || req.process) && self.active_part().is_none() {
            return Err("请先选择要锁定的零件".into());
        }
        let mut fields = LABELS
            .into_iter()
            .zip(&req.numeric)
            .filter_map(|(k, v)| v.is_some().then_some(k))
            .collect::<Vec<_>>();
        if req.pool.is_some() {
            fields.push("工艺池");
        }
        let draft = Draft {
            text: text.trim().to_owned(),
            revision: self.engineering_fingerprint(),
            part: self.selected_part_id.clone(),
            shape: req.shape && !self.form_locked(),
            process: req.process && !self.advisor_goal.locked_part_ids.contains(&self.selected_part_id),
            fields,
            notes: req.notes,
            numeric: req.numeric.clone(),
        };
        self.brief.message.clear();
        self.brief.parse_error.clear();
        if req.pool.is_some()
            || self
                .brief
                .draft
                .as_ref()
                .is_some_and(|d| d.fields.contains(&"工艺池"))
        {
            self.brief.draft_pool = req.pool;
        }
        self.brief.draft = Some(draft);
        Ok(req.numeric)
    }
    pub(super) fn check_draft(&self, text: &str) -> Result<(), String> {
        if !self.brief.parse_error.is_empty() {
            return Err("请修正后重新提取，或重置后手动填写".into());
        }
        if let Some(d) = &self.brief.draft {
            if d.text != text.trim()
                || d.revision != self.engineering_fingerprint()
                || (d.shape || d.process) && d.part != self.selected_part_id
            {
                return Err("说明、设计或选中件已变化，请重新提取或重置".into());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bilingual_requirements_keep_units_and_notes_separate() {
        for text in [
            "更换 STS3250，负载 750g，安全系数 2，锁定所选外形，首批 200 台，放量 5k，单件预算 ¥160，仅用 FDM/CNC",
            "new arm, load 0.75 kg, safety factor 2, keep selected shape, batch 200 -> 5,000, ¥160/unit, only cnc and fdm",
        ]{
            let draft=parse(text).unwrap();
            assert!(draft.notes && draft.shape && !draft.process);
            assert_eq!(draft.numeric,["0.75","2","200","5000","160"].map(|v|Some(v.to_owned())));
            assert_eq!(draft.pool.unwrap(),[ProcessKind::Fdm,ProcessKind::Cnc]);
        }
        assert_eq!(
            parse("首批 1,000，放量 2.5 万").unwrap().numeric[3].as_deref(),
            Some("25000")
        );
    }

    #[test]
    fn ambiguity_is_not_a_requirement() {
        for s in [
            "load 750",
            "load 3 lb",
            "load 2kg?",
            "can we scale to 5k",
            "no fdm, batch 100",
            "不要锁定所选外形，负载1kg",
            "scale 1-5k",
            "首批 1,5",
            "批量 60000",
            "负载 1kg, 负载 3kg",
            "预算-10",
            "only PETG/FDM",
            "STS3250 460mm",
            "batch 150 or 500",
            "load 0.5 kg, fos 0.8",
        ] {
            assert!(parse(s).is_err(), "accepted {s}");
        }
    }
}
