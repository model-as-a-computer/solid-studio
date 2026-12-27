//! A small, local command grammar for the read-only study. Parse the
//! entire line before changing the viewport or the playback source.
#[derive(Debug, PartialEq, Eq, Default, Clone, Copy)]
pub(super) enum Question {
    #[default]
    Help,
    Compare,
    Source,
    Factory,
    Gates,
    Mesh,
    Position,
}
#[derive(Debug, PartialEq, Clone, Copy)]
pub(super) enum Seek {
    Start,
    End,
    Frame(usize),
    Seconds(f64),
    Play,
    Pause,
}
#[derive(Default, Debug, PartialEq)]
pub(super) struct Request {
    pub local: Option<bool>,
    pub candidate: Option<usize>,
    pub field: Option<usize>,
    pub seek: Option<Seek>,
    pub question: Option<Question>,
}

const HELP: &str = "可输入 G1 压力 1s、G2 温度第 6 帧、报告、网格、浇口、对账、档案或 STEP。";

fn once<T>(dest: &mut Option<T>, value: T) -> Result<(), String> {
    if dest.is_some() {
        return Err("每次只选一个方案、数据源、场和时刻。".into());
    }
    *dest = Some(value);
    Ok(())
}

pub(super) fn parse(line: &str) -> Result<Request, String> {
    let mut req = Request::default();
    let line = line.trim().to_ascii_lowercase();
    if line.len() > 256 {
        return Err(HELP.into());
    }
    let mut rest = line.trim_end_matches(['?', '？']);
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('g') {
            if let Some(c) = after.as_bytes().first().filter(|d| d.is_ascii_digit()) {
                if *c > b'3' {
                    return Err("没有该方案，请选择 G0 至 G3。".into());
                }
                once(&mut req.candidate, (c - b'0') as usize)?;
                rest = after[1..].trim_start();
                continue;
            }
        }
        let mut take = |tokens: &[&str]| -> bool {
            if let Some(after) = tokens.iter().find_map(|token| rest.strip_prefix(token)) {
                rest = after.trim_start();
                true
            } else {
                false
            }
        };
        if take(&["档案", "archive", "记录"]) {
            once(&mut req.local, false)?
        } else if take(&["本机预演", "step", "预演", "本机", "preview"]) {
            once(&mut req.local, true)?
        } else if take(&["到达时间", "到达", "波前", "arrival", "front"]) {
            once(&mut req.field, 0)?
        } else if take(&["温度场", "温度", "temperature", "heat"]) {
            once(&mut req.field, 1)?
        } else if take(&["压力场", "压力", "pressure"]) {
            once(&mut req.field, 2)?
        } else if take(&["对账", "比较", "对比", "compare", "锁模力", "clamp"]) {
            once(&mut req.question, Question::Compare)?
        } else if take(&["来源", "source", "provenance"]) {
            once(&mut req.question, Question::Source)?
        } else if take(&["工厂报告", "报告", "report", "pptx"]) {
            once(&mut req.question, Question::Factory)?
        } else if take(&["浇口", "gates", "gate"]) {
            once(&mut req.question, Question::Gates)?
        } else if take(&["网格", "mesh"]) {
            once(&mut req.question, Question::Mesh)?
        } else if take(&["帮助", "help"]) {
            once(&mut req.question, Question::Help)?
        } else if take(&["末帧", "终点", "end"]) {
            once(&mut req.seek, Seek::End)?
        } else if take(&["起点", "start"]) {
            once(&mut req.seek, Seek::Start)?
        } else if take(&["播放", "play"]) {
            once(&mut req.seek, Seek::Play)?
        } else if take(&["暂停", "pause"]) {
            once(&mut req.seek, Seek::Pause)?
        } else {
            let frame = take(&["frame"]);
            let numbered = !frame && take(&["第"]);
            let len = rest
                .bytes()
                .take_while(|c| c.is_ascii_digit() || *c == b'.')
                .count();
            if len == 0 {
                return Err(HELP.into());
            }
            let n = &rest[..len];
            rest = rest[len..].trim_start();
            if frame || rest.starts_with('帧') {
                if !frame {
                    rest = rest.trim_start_matches('帧').trim_start()
                }
                once(
                    &mut req.seek,
                    Seek::Frame(n.parse().map_err(|_| "帧号必须是非负整数")?),
                )?;
            } else if !numbered && (rest.starts_with('秒') || rest.starts_with('s')) {
                rest = rest[rest.chars().next().unwrap().len_utf8()..].trim_start();
                once(
                    &mut req.seek,
                    Seek::Seconds(n.parse().map_err(|_| "请输入有效秒数")?),
                )?;
            } else {
                return Err(HELP.into());
            }
        }
    }
    if req == Request::default() {
        return Err(HELP.into());
    }
    Ok(req)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn archive_prompt_parses_both_languages_and_rejects_ambiguous_or_mutating_commands() {
        assert_eq!(parse("档案 G2 温度第 6 帧"), parse("archive G2 heat frame 6"));
        let q = parse("compare G1 pressure 1.20 s").unwrap();
        assert_eq!(
            (q.candidate, q.field, q.seek, q.question),
            (
                Some(1),
                Some(2),
                Some(Seek::Seconds(1.2)),
                Some(Question::Compare)
            )
        );
        assert_eq!(parse("STEP G0 浇口").unwrap().local, Some(true));
        for q in [
            "G1 G2",
            "G5",
            "温度压力",
            "档案预演",
            "播放并签核",
            "1s 2s",
            "frame 1.5",
            "-7s",
            "清除工程",
            "",
        ] {
            assert!(parse(q).is_err(), "{q}")
        }
    }
}
