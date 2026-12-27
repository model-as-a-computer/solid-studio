//! Read saved sheet values. Don't execute macros, evaluate formulas, follow
//! workbook links, infer a missing quantity or merge rows from different tabs.
use super::Row;
use calamine::{Data, Reader, Xls, Xlsx};
use std::{
    fs::File,
    io::{Cursor, Read},
    path::Path,
};

#[derive(Default)]
struct Columns {
    name: usize,
    quantity: Option<usize>,
    material: Option<usize>,
    comment: Option<usize>,
}

fn cell(row: &[Data], index: Option<usize>) -> String {
    let Some(item) = index.and_then(|i| row.get(i)) else {
        return String::new();
    };
    if matches!(item, Data::Empty | Data::Error(_)) {
        return String::new();
    }
    item.to_string()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn header(row: &[Data]) -> Option<Columns> {
    let names: Vec<_> = row
        .iter()
        .map(|value| {
            value
                .to_string()
                .chars()
                .filter(|c| {
                    !c.is_whitespace() && !matches!(c, '.' | '-' | '_' | '(' | ')' | '（' | '）')
                })
                .collect::<String>()
                .to_lowercase()
        })
        .collect();
    let find = |aliases: &[&str]| {
        aliases
            .iter()
            .find_map(|alias| names.iter().position(|s| s == alias))
    };
    let name = find(&[
        "partid",
        "partnumber",
        "partno",
        "料号",
        "零件编号",
        "物料编码",
        "图号",
        "物料号",
        "零件名称",
        "物料名称",
        "零件名",
        "品名",
        "名称",
        "产品名称",
        "partname",
        "part",
        "component",
        "itemname",
        "name",
        "description",
    ])?;
    let quantity = find(&[
        "qty",
        "quantity",
        "数量",
        "数目",
        "件数",
        "用量",
        "数量pcs",
        "pcs",
        "qtypcs",
        "单台用量",
        "单机用量",
        "数量件",
    ]);
    let material = find(&[
        "material",
        "材料",
        "材质",
        "原料",
        "材料名称",
        "materialname",
        "resin",
    ]);
    let comment = find(&[
        "备注",
        "可靠性",
        "检查记录",
        "故障",
        "失效记录",
        "检查结果",
        "异常",
        "notes",
        "comments",
        "note",
        "comment",
        "failure",
        "remarks",
    ]);
    if quantity.is_none() && material.is_none() && comment.is_none() {
        return None;
    }
    Some(Columns {
        name,
        quantity,
        material,
        comment,
    })
}

fn read_sheets<B: Reader<Cursor<Vec<u8>>>>(
    book: &mut B,
) -> Result<(Vec<Row>, Vec<String>), String> {
    let sheets = book.sheet_names();
    if sheets.len() > 128 {
        return Err("工作表数量超过 128".into());
    }
    let mut rows = Vec::new();
    let mut found = Vec::new();
    for sheet in &sheets {
        let data = book
            .worksheet_range(sheet)
            .map_err(|e| format!("{sheet} · {e:?}"))?;
        let Some((start, _)) = data.start() else {
            continue;
        };
        let mut columns = None;
        let first = rows.len();
        for (i, row) in data.rows().enumerate() {
            if let Some(h) = header(row) {
                columns = Some(h);
                continue;
            }
            let Some(h) = &columns else { continue };
            let name = cell(row, Some(h.name));
            if name.is_empty()
                || matches!(
                    name.to_ascii_lowercase().as_str(),
                    "总计" | "合计" | "小计" | "total" | "subtotal"
                )
            {
                continue;
            }
            let qty = cell(row, h.quantity);
            let quantity = qty
                .parse::<f64>()
                .ok()
                .filter(|n| n.fract() == 0. && *n > 0. && *n <= u32::MAX as f64)
                .map(|n| n as u32);
            let comment = cell(row, h.comment);
            let material = cell(row, h.material);
            let mention = comment.to_lowercase();
            let attention = [
                "破损", "断裂", "开裂", "破裂", "薄弱", "裂纹", "failure", "crack", "fracture",
                "broken",
            ]
            .iter()
            .any(|s| mention.contains(s));
            if rows.len() >= 10_000 || [&name, &comment, &material].iter().any(|s| s.len() > 2048) {
                return Err("表格超过 10,000 行或字段过长，请拆分后导入".into());
            }
            rows.push(Row {
                name,
                quantity,
                material,
                comment,
                attention,
                origin: format!("{sheet} · {}", start as usize + i + 1),
                geometry_sha256: None,
            });
        }
        if first < rows.len() {
            found.push(sheet.clone());
        }
    }
    if rows.is_empty() {
        return Err("未识别零件表头。需要零件名或编号，以及用量、材料或备注中的至少一列。".into());
    }
    Ok((rows, found))
}

pub(super) fn read(path: &Path, kind: &str) -> Result<(Vec<Row>, Vec<String>), String> {
    // Preflight the exact compressed bytes parsed below. Count decompressed
    // bytes, including a sentinel byte, independently of central directory sizes.
    let mut data = Vec::new();
    File::open(path)
        .and_then(|f| f.take(32 * 1024 * 1024 + 1).read_to_end(&mut data))
        .map_err(|e| e.to_string())?;
    if data.len() > 32 * 1024 * 1024 {
        return Err("参考表超过 32 MiB，请先精简工作簿".into());
    }
    if kind == "xls" {
        let mut book = Xls::new(Cursor::new(data)).map_err(|e| format!("无法打开 XLS · {e}"))?;
        return read_sheets(&mut book);
    }
    let mut zip =
        zip::ZipArchive::new(Cursor::new(&data)).map_err(|e| format!("无效 XLSX · {e}"))?;
    if zip.len() > 4096 {
        return Err("工作簿包含过多条目".into());
    }
    let mut left = 96 * 1024 * 1024u64;
    for i in 0..zip.len() {
        let member = zip.by_index(i).map_err(|e| e.to_string())?;
        let header = member.size();
        let n = std::io::copy(&mut member.take(left + 1), &mut std::io::sink())
            .map_err(|e| e.to_string())?;
        if n > left {
            return Err("工作簿解压后超过 96 MiB".into());
        }
        if n != header {
            return Err("工作簿条目长度与目录不匹配".into());
        }
        left -= n;
    }
    drop(zip);
    let mut book = Xlsx::new(Cursor::new(data)).map_err(|e| format!("无法打开 XLSX · {e}"))?;
    read_sheets(&mut book)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quantities_are_validated_and_sheet_row_numbers_are_preserved() {
        let data = calamine::Range::from_sparse(vec![
            calamine::Cell::new((5, 2), Data::String("Part No.".into())),
            calamine::Cell::new((5, 4), Data::String("数量 (pcs)".into())),
            calamine::Cell::new((6, 2), Data::String("P3".into())),
            calamine::Cell::new((7, 2), Data::String("P4".into())),
            calamine::Cell::new((7, 4), Data::Float(1.5)),
        ]);
        let cols = header(data.rows().next().unwrap()).unwrap();
        assert_eq!(cols.name, 0);
        assert_eq!(cols.quantity, Some(2));
        assert_eq!(cell(data.rows().nth(1).unwrap(), cols.quantity), "");
        assert_eq!(cell(data.rows().nth(2).unwrap(), cols.quantity), "1.5");
        assert!(header(&[Data::String("BOM".into())]).is_none());
    }
}
