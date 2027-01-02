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
    description: Option<usize>,
    link: Option<usize>,
    variants: Vec<(String, usize)>,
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
        "零件代号",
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
    let description = find(&[
        "零件名称",
        "物料名称",
        "零件名",
        "品名",
        "名称",
        "partname",
        "description",
    ])
    .filter(|&idx| idx != name);
    let link = find(&["urdflink", "urdflinkid", "连杆编号", "连杆名称", "urdf连杆"]);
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
        "单机数量",
        "数量件",
    ]);
    let material = find(&[
        "material",
        "材料",
        "材质",
        "原料",
        "材料名称",
        "材料要求",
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
    let variants: Vec<_> = (0..row.len())
        .filter_map(|i| {
            let s = cell(row, Some(i));
            let tag = s
                .strip_suffix("单机数量")
                .or_else(|| s.strip_suffix("单机用量"))?
                .trim();
            (!tag.is_empty()).then(|| (tag.to_owned(), i))
        })
        .collect();
    if quantity.is_none()
        && material.is_none()
        && comment.is_none()
        && variants.is_empty()
        && link.is_none()
    {
        return None;
    }
    Some(Columns {
        name,
        description,
        link,
        variants,
        quantity,
        material,
        comment,
    })
}

fn count(s: &str) -> Option<u32> {
    let n = s.parse::<f64>().ok()?;
    (n.fract() == 0. && (0.0..=u32::MAX as f64).contains(&n)).then_some(n as u32)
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
                let mut seen = std::collections::BTreeSet::new();
                if h.variants.len() > 32
                    || h.variants
                        .iter()
                        .any(|(k, _)| k.len() > 128 || !seen.insert(k))
                {
                    return Err(format!("{sheet} · 配置列重复、过长或超过 32 列"));
                }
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
            let quantity = count(&cell(row, h.quantity)).filter(|&n| n > 0);
            let quantities = h
                .variants
                .iter()
                .map(|(k, idx)| (k.clone(), count(&cell(row, Some(*idx)))))
                .collect();
            let description = cell(row, h.description);
            let urdf_link = cell(row, h.link);
            let comment = cell(row, h.comment);
            let material = cell(row, h.material);
            let mention = comment.to_lowercase();
            let attention = [
                "破损", "断裂", "开裂", "破裂", "薄弱", "裂纹", "failure", "crack", "fracture",
                "broken",
            ]
            .iter()
            .any(|s| mention.contains(s));
            if rows.len() >= 10_000
                || [&name, &comment, &material, &description, &urdf_link]
                    .iter()
                    .any(|s| s.len() > 2048)
            {
                return Err("表格超过 10,000 行或字段过长，请拆分后导入".into());
            }
            rows.push(Row {
                name,
                description,
                urdf_link,
                quantities,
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
    fn manufacturing_variants_are_not_combined_or_treated_as_one_column() {
        let cols = header(
            &[
                "料号",
                "零件名称",
                "材料要求",
                "5DOF 运控头\n单机数量",
                "7DOF 运控头\n单机数量",
                "URDF Link",
            ]
            .map(|s| Data::String(s.into())),
        )
        .unwrap();
        assert_eq!(cols.quantity, None);
        assert_eq!(cols.description, Some(1));
        assert_eq!(cols.material, Some(2));
        assert_eq!(cols.link, Some(5));
        assert_eq!(
            cols.variants,
            vec![
                ("5DOF 运控头".to_string(), 3),
                ("7DOF 运控头".to_string(), 4)
            ]
        );
        assert_eq!(count("0"), Some(0));
        for bad in ["", "-2", "1.5", "NaN", "4294967296"] {
            assert_eq!(count(bad), None);
        }
    }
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
