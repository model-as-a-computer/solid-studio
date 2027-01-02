use std::fs::File;
use std::io::Write;
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

#[derive(Debug, Clone)]
pub enum CellValue {
    Text(String),
    Number(f64),
    Formula { expr: String, cached: f64 },
}

#[derive(Debug, Clone)]
pub struct SheetSpec {
    pub name: String,
    pub rows: Vec<Vec<CellValue>>,
}

/// Write a real, standards-compliant Office Open XML `.xlsx` workbook (ECMA-376 SpreadsheetML).
pub fn write_xlsx_file(out_path: &Path, sheets: &[SheetSpec]) -> Result<(), String> {
    write_xlsx_with_widths(out_path, sheets, &[])
}

/// Tabular review exports may need wider columns for part numbers and link
/// names. Empty widths preserve the original workbook layout.
pub fn write_xlsx_with_widths(
    out_path: &Path,
    sheets: &[SheetSpec],
    widths: &[u8],
) -> Result<(), String> {
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = File::create(out_path).map_err(|e| e.to_string())?;
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    // 1. [Content_Types].xml
    let mut ct = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
"#,
    );
    for idx in 0..sheets.len() {
        ct.push_str(&format!(
            "  <Override PartName=\"/xl/worksheets/sheet{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>\n",
            idx + 1
        ));
    }
    ct.push_str("</Types>\n");
    zip.start_file("[Content_Types].xml", opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(ct.as_bytes()).map_err(|e| e.to_string())?;

    // 2. _rels/.rels
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>
"#;
    zip.start_file("_rels/.rels", opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(root_rels.as_bytes())
        .map_err(|e| e.to_string())?;

    // 3. xl/workbook.xml
    let mut wb = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>
"#,
    );
    for (idx, sh) in sheets.iter().enumerate() {
        wb.push_str(&format!(
            "    <sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"/>\n",
            xml_escape(&sh.name),
            idx + 1,
            idx + 1
        ));
    }
    wb.push_str("  </sheets>\n</workbook>\n");
    zip.start_file("xl/workbook.xml", opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(wb.as_bytes()).map_err(|e| e.to_string())?;

    // 4. xl/_rels/workbook.xml.rels
    let mut wb_rels = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
"#,
    );
    for idx in 0..sheets.len() {
        wb_rels.push_str(&format!(
            "  <Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{}.xml\"/>\n",
            idx + 1,
            idx + 1
        ));
    }
    wb_rels.push_str(&format!(
        "  <Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\n",
        sheets.len() + 1
    ));
    wb_rels.push_str("</Relationships>\n");
    zip.start_file("xl/_rels/workbook.xml.rels", opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(wb_rels.as_bytes())
        .map_err(|e| e.to_string())?;

    // 5. xl/styles.xml
    let styles = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <fonts count="2">
    <font><sz val="11"/><name val="Calibri"/></font>
    <font><b/><sz val="11"/><color rgb="FFFFFFFF"/><name val="Calibri"/></font>
  </fonts>
  <fills count="3">
    <fill><patternFill patternType="none"/></fill>
    <fill><patternFill patternType="gray125"/></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FF2B2B2F"/><bgColor indexed="64"/></patternFill></fill>
  </fills>
  <borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>
  <cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
  <cellXfs count="2">
    <xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
    <xf numFmtId="0" fontId="1" fillId="2" borderId="0" xfId="0" applyFont="1" applyFill="1"/>
  </cellXfs>
</styleSheet>
"#;
    zip.start_file("xl/styles.xml", opts)
        .map_err(|e| e.to_string())?;
    zip.write_all(styles.as_bytes())
        .map_err(|e| e.to_string())?;

    // 6. xl/worksheets/sheet{i}.xml
    for (idx, sh) in sheets.iter().enumerate() {
        let mut xml = String::with_capacity(16 * 1024);
        xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n");
        xml.push_str(
            "<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\n",
        );
        if !widths.is_empty() {
            xml.push_str(r#"<sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews><cols>"#);
            for (i, width) in widths.iter().enumerate() {
                let n = i + 1;
                xml.push_str(&format!(
                    r#"<col min="{n}" max="{n}" width="{width}" customWidth="1"/>"#
                ));
            }
            xml.push_str("</cols>\n");
        }
        xml.push_str("  <sheetData>\n");
        for (r_idx, row) in sh.rows.iter().enumerate() {
            let r_num = r_idx + 1;
            let style = if r_idx == 0 { " s=\"1\"" } else { "" };
            xml.push_str(&format!("    <row r=\"{}\">", r_num));
            for (c_idx, cell) in row.iter().enumerate() {
                let col_ref = format!("{}{}", col_letter(c_idx), r_num);
                match cell {
                    CellValue::Text(t) => {
                        xml.push_str(&format!(
                            "<c r=\"{}\"{} t=\"inlineStr\"><is><t>{}</t></is></c>",
                            col_ref,
                            style,
                            xml_escape(t)
                        ));
                    }
                    CellValue::Number(n) => {
                        xml.push_str(&format!("<c r=\"{}\"{}><v>{}</v></c>", col_ref, style, n));
                    }
                    CellValue::Formula { expr, cached } => {
                        xml.push_str(&format!(
                            "<c r=\"{}\"{}><f>{}</f><v>{}</v></c>",
                            col_ref,
                            style,
                            xml_escape(expr),
                            cached
                        ));
                    }
                }
            }
            xml.push_str("</row>\n");
        }
        xml.push_str("  </sheetData>\n");
        if let Some(header) = sh
            .rows
            .first()
            .filter(|h| !widths.is_empty() && !h.is_empty())
        {
            let end = col_letter(header.len() - 1);
            xml.push_str(&format!(
                "<autoFilter ref=\"A1:{end}{}\"/>\n",
                sh.rows.len()
            ));
        }
        xml.push_str("</worksheet>\n");

        zip.start_file(format!("xl/worksheets/sheet{}.xml", idx + 1), opts)
            .map_err(|e| e.to_string())?;
        zip.write_all(xml.as_bytes()).map_err(|e| e.to_string())?;
    }

    zip.finish().map_err(|e| e.to_string())?;
    Ok(())
}

fn col_letter(mut idx: usize) -> String {
    let mut chars = Vec::new();
    loop {
        chars.push((b'A' + (idx % 26) as u8) as char);
        if idx < 26 {
            break;
        }
        idx = idx / 26 - 1;
    }
    chars.reverse();
    chars.into_iter().collect()
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
