//! Sparse, read-only OOXML preview. Never evaluate workbook formulas, open
//! external relationships or allocate a rectangle from a worksheet dimension.
use calamine::{expand_shared_formula, ExcelDateTime, ExcelDateTimeType};
use quick_xml::{
    events::{BytesStart, Event},
    Reader,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufReader, Read, Seek};
use zip::ZipArchive;

use super::model::{
    PreviewCell, PreviewCellStyle, PreviewMergedRange, PreviewSheet, StructuredPreview,
    WorkbookPreviewLimits, WORKBOOK_MAX_COLUMNS, WORKBOOK_MAX_ROWS, WORKBOOK_MAX_SHEETS,
};

type Pos = (u32, u32);
const ROWS: u32 = 1_048_576;
const COLS: u32 = 16_384;
const XML_LIMIT: u64 = 64 * 1024 * 1024;
const DIRECTORY_LIMIT: u64 = 4 * 1024 * 1024;
const TEXT_LIMIT: usize = 2 * 1024 * 1024;
const CELL_LIMIT: usize = WORKBOOK_MAX_ROWS * WORKBOOK_MAX_COLUMNS;

fn attr(tag: &BytesStart<'_>, key: &[u8]) -> Option<String> {
    tag.attributes()
        .flatten()
        .find(|a| a.key.local_name().as_ref() == key)
        .and_then(|a| {
            quick_xml::escape::unescape(std::str::from_utf8(&a.value).ok()?)
                .ok()
                .map(|s| s.into_owned())
        })
}

fn int(tag: &BytesStart<'_>, key: &[u8]) -> Option<u32> {
    attr(tag, key)?.parse().ok()
}

fn size(tag: &BytesStart<'_>, key: &[u8]) -> Option<f32> {
    attr(tag, key)?
        .parse::<f32>()
        .ok()
        .filter(|n| n.is_finite() && *n >= 0.)
}

fn flag(tag: &BytesStart<'_>, key: &[u8]) -> bool {
    matches!(attr(tag, key).as_deref(), Some("1" | "true"))
}

// Validate actual reads as well as ZIP metadata. The caller already bounds
// compressed input and owns the authorized handle.
fn visit<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    path: &str,
    max: u64,
    mut event: impl FnMut(&Event<'_>) -> Result<(), String>,
) -> Result<(), String> {
    let entry = zip
        .by_name(path)
        .map_err(|e| format!("XLSX part {path}: {e}"))?;
    if entry.size() > max {
        return Err("Expanded XLSX part exceeds the preview budget.".into());
    }
    let mut reader = Reader::from_reader(BufReader::new(entry.take(max + 1)));
    reader.config_mut().expand_empty_elements = true;
    let mut depth = 0usize;
    let mut buf = Vec::new();
    loop {
        buf.clear();
        let item = reader
            .read_event_into(&mut buf)
            .map_err(|e| e.to_string())?;
        if reader.buffer_position() > max || item.len() > 2 * TEXT_LIMIT {
            return Err("Expanded XLSX data exceeds the preview budget.".into());
        }
        match &item {
            Event::DocType(_) => return Err("Document types are not supported in XLSX.".into()),
            Event::Start(_) => {
                depth += 1;
                if depth > 128 {
                    return Err("Excessive XLSX nesting.".into());
                }
            }
            Event::End(_) => depth = depth.checked_sub(1).ok_or("Unexpected XLSX closing tag.")?,
            Event::Eof if depth == 0 => break,
            Event::Eof => return Err("Incomplete XLSX document.".into()),
            _ => {}
        }
        event(&item)?;
    }
    Ok(())
}

fn append_text(out: &mut String, event: &Event<'_>) -> Result<(), String> {
    match event {
        Event::Text(s) => out.push_str(&s.decode().map_err(|e| e.to_string())?),
        Event::CData(s) => out.push_str(&s.decode().map_err(|e| e.to_string())?),
        Event::GeneralRef(e) => {
            if let Some(c) = e.resolve_char_ref().map_err(|e| e.to_string())? {
                out.push(c)
            } else {
                let name = e.decode().map_err(|e| e.to_string())?;
                out.push_str(
                    quick_xml::escape::resolve_predefined_entity(&name)
                        .ok_or("Unsupported XLSX entity.")?,
                );
            }
        }
        _ => {}
    }
    if out.len() > 256 * 1024 {
        return Err("Oversized XLSX cell.".into());
    }
    Ok(())
}

fn address(text: &str) -> Option<Pos> {
    let mut col = 0u32;
    let text = text.trim_start_matches('$');
    let mut bytes = text.bytes().peekable();
    while bytes.peek().is_some_and(u8::is_ascii_alphabetic) {
        col = col * 26 + u32::from(bytes.next()?.to_ascii_uppercase() - b'A' + 1);
        if col > COLS {
            return None;
        }
    }
    let row: u32 = text[text.len() - bytes.len()..]
        .trim_start_matches('$')
        .parse()
        .ok()?;
    (col > 0 && (1..=ROWS).contains(&row)).then(|| (row - 1, col - 1))
}

#[derive(Default)]
struct Book {
    tabs: Vec<(String, String, bool)>,
    paths: HashMap<String, String>,
    epoch_1904: bool,
}

fn book<R: Read + Seek>(zip: &mut ZipArchive<R>) -> Result<Book, String> {
    let mut book = Book::default();
    visit(
        zip,
        "xl/_rels/workbook.xml.rels",
        DIRECTORY_LIMIT,
        |event| {
            if let Event::Start(tag) = event {
                if tag.local_name().as_ref() == b"Relationship"
                    && attr(tag, b"TargetMode").is_none_or(|v| v.eq_ignore_ascii_case("internal"))
                    && attr(tag, b"Type").is_some_and(|v| v.ends_with("/worksheet"))
                {
                    if let (Some(key), Some(target)) = (attr(tag, b"Id"), attr(tag, b"Target")) {
                        let target = target.trim_start_matches('/').trim_start_matches("./");
                        if !target.contains([':', '\\']) && !target.split('/').any(|s| s == "..") {
                            book.paths.insert(
                                key,
                                if target.starts_with("xl/") {
                                    target.into()
                                } else {
                                    format!("xl/{target}")
                                },
                            );
                        }
                    }
                }
            }
            Ok(())
        },
    )?;
    let mut seen = HashSet::new();
    visit(zip, "xl/workbook.xml", DIRECTORY_LIMIT, |event| {
        if let Event::Start(tag) = event {
            match tag.local_name().as_ref() {
                b"workbookPr" => book.epoch_1904 = flag(tag, b"date1904"),
                b"sheet" => {
                    let name = attr(tag, b"name").ok_or("Missing worksheet name.")?;
                    let id = attr(tag, b"id").ok_or("Missing worksheet relationship.")?;
                    let hidden = matches!(
                        attr(tag, b"state").as_deref(),
                        Some("hidden" | "veryHidden")
                    );
                    if let Some(path) = book.paths.get(&id) {
                        // A crafted manifest must not multiply the expansion
                        // budget by pointing many tabs at the same XML part.
                        if !seen.insert(path) {
                            return Err("Duplicate XLSX worksheet target.".into());
                        }
                        book.tabs.push((name, id, hidden));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    })?;
    if book.tabs.is_empty() {
        return Err("No readable worksheets.".into());
    }
    Ok(book)
}

fn rgb(raw: &str) -> Option<String> {
    if !matches!(raw.len(), 6 | 8) || !raw.bytes().all(|ch| ch.is_ascii_hexdigit()) {
        return None;
    }
    Some(format!("#{}", &raw[raw.len() - 6..]))
}

fn color(tag: &BytesStart<'_>, theme: &[String]) -> Option<String> {
    if let Some(raw) = attr(tag, b"rgb") {
        return rgb(&raw);
    }
    if let Some(i) = int(tag, b"indexed") {
        return [
            "000000", "FFFFFF", "FF0000", "00FF00", "0000FF", "FFFF00", "FF00FF", "00FFFF",
        ]
        .get((if i < 16 { i % 8 } else { i }) as usize)
        .and_then(|v| rgb(v));
    }
    let raw = theme.get(int(tag, b"theme")? as usize)?;
    let tint = attr(tag, b"tint")
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(0.)
        .clamp(-1., 1.);
    let mut result = "#".to_owned();
    for i in [0, 2, 4] {
        let x = u8::from_str_radix(raw.get(i..i + 2)?, 16).ok()? as f32;
        let c = if tint <= 0. {
            x * (1. + tint)
        } else {
            x + (255. - x) * tint
        };
        result.push_str(&format!("{:02X}", c.round() as u8));
    }
    Some(result)
}

fn builtin_format(id: u32) -> Option<&'static str> {
    Some(match id {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        5 | 6 => "$#,##0",
        7 | 8 => "$#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        14 | 27..=31 | 36 | 50..=58 => "yyyy-mm-dd",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 | 32..=35 => "h:mm",
        21 => "h:mm:ss",
        22 => "yyyy-mm-dd h:mm",
        37 | 38 | 41 => "#,##0;(#,##0)",
        39 | 40 | 43 => "#,##0.00;(#,##0.00)",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mm:ss.0",
        48 => "##0.0E+0",
        _ => return None,
    })
}

fn styles<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    parts: &HashSet<String>,
) -> Result<Vec<PreviewCellStyle>, String> {
    let mut theme = [
        "FFFFFF", "000000", "E7E6E6", "44546A", "4472C4", "ED7D31", "A5A5A5", "FFC000", "5B9BD5",
        "70AD47", "0563C1", "954F72",
    ]
    .map(String::from);
    if parts.contains("xl/theme/theme1.xml") {
        let mut slot = None;
        let mut colors = false;
        visit(zip, "xl/theme/theme1.xml", DIRECTORY_LIMIT, |event| {
            match event {
                Event::Start(tag) if tag.local_name().as_ref() == b"clrScheme" => colors = true,
                Event::End(tag) if tag.local_name().as_ref() == b"clrScheme" => colors = false,
                Event::Start(tag) if colors => {
                    let name = tag.local_name();
                    if matches!(name.as_ref(), b"srgbClr" | b"sysClr") {
                        if let (Some(i), Some(value)) = (
                            slot,
                            attr(tag, b"lastClr")
                                .or_else(|| attr(tag, b"val"))
                                .filter(|s| {
                                    s.len() == 6 && s.bytes().all(|c| c.is_ascii_hexdigit())
                                }),
                        ) {
                            theme[i] = value;
                        }
                    } else {
                        slot = [
                            "lt1", "dk1", "lt2", "dk2", "accent1", "accent2", "accent3", "accent4",
                            "accent5", "accent6", "hlink", "folHlink",
                        ]
                        .iter()
                        .position(|key| key.as_bytes() == name.as_ref());
                    }
                }
                _ => {}
            }
            Ok(())
        })?;
    }
    let mut styles = Vec::new();
    if !parts.contains("xl/styles.xml") {
        return Ok(styles);
    }
    let mut fonts: Vec<PreviewCellStyle> = Vec::new();
    let mut fills = Vec::new();
    let mut borders = Vec::new();
    let mut formats = HashMap::new();
    let mut section = Vec::new();
    let mut cell_format = None;
    let mut format_bytes = 0usize;
    visit(zip, "xl/styles.xml", DIRECTORY_LIMIT, |event| {
        match event {
            Event::Start(tag) => {
                let name = tag.local_name();
                let n = name.as_ref();
                if matches!(
                    n,
                    b"fonts" | b"fills" | b"borders" | b"cellXfs" | b"numFmts"
                ) {
                    section = n.to_vec();
                }
                match (section.as_slice(), n) {
                    (b"numFmts", b"numFmt") => {
                        if let (Some(key), Some(code)) = (
                            int(tag, b"numFmtId"),
                            attr(tag, b"formatCode").filter(|s| s.len() <= 1024),
                        ) {
                            formats.insert(key, code);
                        }
                    }
                    (b"fonts", b"font") => fonts.push(PreviewCellStyle::default()),
                    (b"fonts", _) => {
                        if let Some(font) = fonts.last_mut() {
                            let on = || {
                                !matches!(
                                    attr(tag, b"val").as_deref(),
                                    Some("0" | "false" | "none")
                                )
                            };
                            match n {
                                b"b" => font.bold = on(),
                                b"i" => font.italic = on(),
                                b"u" => font.underline = on(),
                                b"strike" => font.strike = on(),
                                b"sz" => font.font_size = size(tag, b"val"),
                                b"color" => font.color = color(tag, &theme),
                                _ => {}
                            }
                        }
                    }
                    (b"fills", b"fill") => fills.push(None),
                    (b"fills", b"fgColor") => {
                        if let Some(fill) = fills.last_mut() {
                            *fill = color(tag, &theme);
                        }
                    }
                    (b"borders", b"border") => borders.push(0u8),
                    (b"borders", _) if attr(tag, b"style").is_some_and(|s| s != "none") => {
                        if let Some(border) = borders.last_mut() {
                            *border |= match n {
                                b"top" => 1,
                                b"right" => 2,
                                b"bottom" => 4,
                                b"left" => 8,
                                _ => 0,
                            };
                        }
                    }
                    (b"cellXfs", b"xf") => {
                        let mut style = fonts
                            .get(int(tag, b"fontId").unwrap_or(0) as usize)
                            .cloned()
                            .unwrap_or_default();
                        style.background = fills
                            .get(int(tag, b"fillId").unwrap_or(0) as usize)
                            .cloned()
                            .flatten();
                        style.borders = borders
                            .get(int(tag, b"borderId").unwrap_or(0) as usize)
                            .copied()
                            .unwrap_or(0);
                        let id = int(tag, b"numFmtId").unwrap_or(0);
                        style.number_format = formats
                            .get(&id)
                            .cloned()
                            .or_else(|| builtin_format(id).map(String::from));
                        format_bytes += style.number_format.as_ref().map_or(0, String::len);
                        cell_format = Some(style);
                    }
                    (b"cellXfs", b"alignment") => {
                        if let Some(style) = cell_format.as_mut() {
                            style.wrap = flag(tag, b"wrapText");
                            style.horizontal = attr(tag, b"horizontal").filter(|v| v.len() < 24);
                            style.vertical = attr(tag, b"vertical").filter(|v| v.len() < 24);
                        }
                    }
                    _ => {}
                }
                if fonts.len() + fills.len() + borders.len() + styles.len() > 100_000
                    || format_bytes > TEXT_LIMIT
                {
                    return Err("Excessive XLSX formatting.".into());
                }
            }
            Event::End(tag) => {
                if tag.local_name().as_ref() == b"xf" {
                    if let Some(style) = cell_format.take() {
                        styles.push(style);
                    }
                }
                if tag.local_name().as_ref() == section {
                    section.clear();
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(styles)
}

#[derive(Default)]
struct Draft {
    pos: Pos,
    style: Option<u32>,
    kind: String,
    value: String,
    formula: String,
    shared: Option<u32>,
    has_data: bool,
}

fn within(pos: Pos, start: Pos) -> bool {
    pos.0 >= start.0
        && pos.1 >= start.1
        && pos.0 - start.0 < WORKBOOK_MAX_ROWS as u32
        && pos.1 - start.1 < WORKBOOK_MAX_COLUMNS as u32
}

fn read_sheet<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    path: &str,
    sheet: &mut PreviewSheet,
    requested: Pos,
) -> Result<(), String> {
    let mut first = (ROWS, COLS);
    let mut last = (0, 0);
    let mut draft = Draft::default();
    let mut next = (0u32, 0u32);
    let mut field = 0;
    let mut in_cell = false;
    let mut phonetic = false;
    let mut shared = HashMap::new();
    let mut sizes = Vec::new();
    let mut ranges = Vec::new();
    let mut cells = BTreeMap::new();
    let mut row_style = None;
    let mut capture = true;
    let mut used_bytes = 0usize;
    let mut stop = None;
    let mut formula_bytes = 0usize;
    visit(zip, path, XML_LIMIT, |event| {
        match event {
            Event::Start(tag) => match tag.local_name().as_ref() {
                b"col" => {
                    if let (Some(a), Some(b)) = (int(tag, b"min"), int(tag, b"max")) {
                        if a > 0 && a <= b && b <= COLS {
                            let width = if flag(tag, b"hidden") {
                                Some(0.)
                            } else {
                                size(tag, b"width")
                            };
                            sizes.push((a - 1, b - 1, width, int(tag, b"style")));
                            if sizes.len() > COLS as usize {
                                return Err("Excessive XLSX column spans.".into());
                            }
                        }
                    }
                }
                b"row" => {
                    if let Some(n) = int(tag, b"r") {
                        next.0 = n.checked_sub(1).ok_or("Invalid XLSX row.")?;
                    }
                    next.1 = 0;
                    row_style = int(tag, b"s");
                    if next.0 >= requested.0
                        && next.0
                            < requested
                                .0
                                .max(first.0)
                                .saturating_add(WORKBOOK_MAX_ROWS as u32)
                    {
                        let height = if flag(tag, b"hidden") {
                            Some(0.)
                        } else {
                            size(tag, b"ht")
                        };
                        if let Some(height) = height {
                            if sheet.row_heights.len() < 2 * WORKBOOK_MAX_ROWS {
                                sheet.row_heights.insert(next.0, height);
                            }
                        }
                    }
                }
                b"c" => {
                    let pos = match attr(tag, b"r") {
                        Some(text) => address(&text).ok_or("Invalid XLSX cell reference.")?,
                        None => next,
                    };
                    if pos.0 >= ROWS || pos.1 >= COLS {
                        return Err("Cell is outside the XLSX grid.".into());
                    }
                    next = (pos.0, pos.1 + 1);
                    let top_left = (
                        first.0.min(pos.0).max(requested.0),
                        first.1.min(pos.1).max(requested.1),
                    );
                    capture = stop.is_none() && within(pos, top_left);
                    draft = Draft {
                        pos,
                        style: int(tag, b"s").or(row_style),
                        kind: attr(tag, b"t").unwrap_or_default(),
                        ..Default::default()
                    };
                    in_cell = true;
                }
                b"f" if in_cell => {
                    if attr(tag, b"t").as_deref() == Some("shared") {
                        draft.shared = int(tag, b"si");
                    }
                    draft.has_data = true;
                    field = 2;
                }
                b"rPh" => phonetic = true,
                b"v" | b"t" if in_cell && !phonetic => field = 1,
                b"mergeCell" => {
                    if let Some(range) = attr(tag, b"ref") {
                        if let Some((a, b)) = range
                            .split_once(':')
                            .and_then(|(a, b)| Some((address(a)?, address(b)?)))
                        {
                            if a.0 <= b.0 && a.1 <= b.1 {
                                first = (first.0.min(a.0), first.1.min(a.1));
                                last = (last.0.max(b.0), last.1.max(b.1));
                                if ranges.len() >= 65536 {
                                    return Err("Excessive XLSX merged regions.".into());
                                }
                                ranges.push((a, b));
                            }
                        }
                    }
                }
                _ => {}
            },
            Event::End(tag) => match tag.local_name().as_ref() {
                b"row" => next.0 = next.0.saturating_add(1),
                b"v" | b"f" | b"t" => field = 0,
                b"rPh" => phonetic = false,
                b"c" if in_cell => {
                    in_cell = false;
                    let pos = draft.pos;
                    if draft.has_data {
                        first = (first.0.min(pos.0), first.1.min(pos.1));
                        last = (last.0.max(pos.0), last.1.max(pos.1));
                    }
                    if let Some(id) = draft.shared {
                        if !draft.formula.is_empty() {
                            formula_bytes += draft.formula.len();
                            if shared.len() > 65536 || formula_bytes > TEXT_LIMIT {
                                return Err("Excessive shared XLSX formulas.".into());
                            }
                            shared.insert(id, (pos, draft.formula.clone()));
                        } else if capture {
                            if let Some((anchor, text)) = shared.get(&id) {
                                draft.formula = expand_shared_formula(text, *anchor, pos)
                                    .map_err(|e| e.to_string())?;
                            }
                        }
                    }
                    if capture && (draft.has_data || draft.style.is_some()) {
                        used_bytes =
                            used_bytes.saturating_add(draft.value.len() + draft.formula.len());
                        if used_bytes > TEXT_LIMIT {
                            stop = Some(pos);
                        } else {
                            if cells.len() >= CELL_LIMIT * 2 {
                                let start = (requested.0.max(first.0), requested.1.max(first.1));
                                cells.retain(|pos, _| within(*pos, start));
                            }
                            cells.insert(
                                pos,
                                PreviewCell {
                                    row: pos.0,
                                    column: pos.1,
                                    value: std::mem::take(&mut draft.value),
                                    data_type: std::mem::take(&mut draft.kind),
                                    formula: (!draft.formula.is_empty())
                                        .then(|| std::mem::take(&mut draft.formula)),
                                    style: draft.style,
                                    display: None,
                                },
                            );
                        }
                    }
                }
                _ => {}
            },
            Event::Text(_) | Event::CData(_) | Event::GeneralRef(_) if field > 0 => {
                draft.has_data = true;
                if field == 2 && (capture || draft.shared.is_some()) {
                    append_text(&mut draft.formula, event)?;
                } else if field == 1 && capture {
                    append_text(&mut draft.value, event)?;
                }
            }
            _ => {}
        }
        Ok(())
    })?;
    sheet.loaded = true;
    if first.0 == ROWS {
        return Ok(());
    }
    if requested.0 > last.0 || requested.1 > last.1 {
        return Err("The requested XLSX range is outside the sheet.".into());
    }
    sheet.origin_row = first.0;
    sheet.origin_column = first.1;
    sheet.start_row = first.0.max(requested.0);
    sheet.start_column = first.1.max(requested.1);
    sheet.row_count = (last.0 - first.0 + 1) as usize;
    sheet.column_count = (last.1 - first.1 + 1) as usize;
    sheet.preview_row_count = ((last.0 - sheet.start_row + 1) as usize).min(WORKBOOK_MAX_ROWS);
    sheet.preview_column_count =
        ((last.1 - sheet.start_column + 1) as usize).min(WORKBOOK_MAX_COLUMNS);
    if let Some(pos) = stop {
        shorter_window(sheet, pos)?;
    }
    let start = (sheet.start_row, sheet.start_column);
    let mut col_styles = BTreeMap::new();
    for col in sheet.start_column..sheet.start_column + sheet.preview_column_count as u32 {
        if let Some((_, _, width, style)) = sizes
            .iter()
            .rev()
            .find(|(a, b, _, _)| *a <= col && col <= *b)
        {
            if let Some(width) = width {
                sheet.column_widths.insert(col - start.1, *width);
            }
            if let Some(style) = style {
                col_styles.insert(col, *style);
            }
        }
    }
    sheet.row_heights = std::mem::take(&mut sheet.row_heights)
        .into_iter()
        .filter(|(r, _)| *r >= start.0 && *r < start.0 + sheet.preview_row_count as u32)
        .map(|(r, h)| (r - start.0, h))
        .collect();
    for (pos, mut cell) in cells {
        if !within(pos, start) || pos.0 > last.0 || pos.1 > last.1 {
            continue;
        }
        cell.style = cell.style.or_else(|| col_styles.get(&pos.1).copied());
        cell.row -= start.0;
        cell.column -= start.1;
        sheet.cells.push(cell);
    }
    for (a, b) in ranges {
        if b.0 < start.0
            || b.1 < start.1
            || a.0 >= start.0 + sheet.preview_row_count as u32
            || a.1 >= start.1 + sheet.preview_column_count as u32
        {
            continue;
        }
        sheet.merged_ranges.push(PreviewMergedRange {
            start_row: a.0.saturating_sub(start.0),
            start_column: a.1.saturating_sub(start.1),
            end_row: (b.0 - start.0).min(sheet.preview_row_count as u32 - 1),
            end_column: (b.1 - start.1).min(sheet.preview_column_count as u32 - 1),
        });
    }
    Ok(())
}

fn shorter_window(sheet: &mut PreviewSheet, pos: Pos) -> Result<(), String> {
    if pos.0 > sheet.start_row {
        sheet.preview_row_count = sheet
            .preview_row_count
            .min((pos.0 - sheet.start_row) as usize);
    } else if pos.1 > sheet.start_column {
        sheet.preview_column_count = sheet
            .preview_column_count
            .min((pos.1 - sheet.start_column) as usize);
    } else {
        return Err("Cell exceeds the XLSX preview budget.".into());
    }
    Ok(())
}

fn shared_strings<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    needed: &HashSet<u32>,
) -> Result<HashMap<u32, String>, String> {
    let mut result = HashMap::new();
    if needed.is_empty() {
        return Ok(result);
    }
    let mut index = 0;
    let mut active = false;
    let mut phonetic = false;
    let mut text = String::new();
    // Ignore untrusted uniqueCount hints. Keep only strings referenced by
    // this window, without repeatedly expanding duplicates into each cell.
    visit(zip, "xl/sharedStrings.xml", XML_LIMIT, |event| {
        match event {
            Event::Start(t) if t.local_name().as_ref() == b"rPh" => phonetic = true,
            Event::End(t) if t.local_name().as_ref() == b"rPh" => phonetic = false,
            Event::Start(t) if t.local_name().as_ref() == b"t" => {
                active = !phonetic && needed.contains(&index)
            }
            Event::End(t) if t.local_name().as_ref() == b"t" => active = false,
            Event::End(t) if t.local_name().as_ref() == b"si" => {
                if needed.contains(&index) {
                    result.insert(index, std::mem::take(&mut text));
                }
                index += 1;
            }
            e if active => append_text(&mut text, e)?,
            _ => {}
        }
        Ok(())
    })?;
    Ok(result)
}

fn date_value(value: &str, format: &str, epoch_1904: bool) -> Option<String> {
    let serial = value.parse::<f64>().ok()?;
    if !(0.0..2_958_466.0).contains(&serial) {
        return None;
    }
    let mut code = String::new();
    let mut quoted = false;
    let mut escape = false;
    let mut bracket = false;
    for c in format.chars() {
        if escape {
            escape = false;
            continue;
        }
        if c == '"' {
            quoted = !quoted;
            continue;
        }
        if quoted {
            continue;
        }
        match c {
            '\\' | '_' | '*' => escape = true,
            '[' => bracket = true,
            ']' => bracket = false,
            ';' => break,
            _ if !bracket => code.push(c.to_ascii_lowercase()),
            _ => {}
        }
    }
    let date = code.contains(['y', 'd']) || (code.contains('m') && !code.contains(['s', 'h', ':']));
    let time = code.contains(['h', 's', ':']);
    if !date && !time {
        return None;
    }
    let (y, m, d, h, min, s, _) =
        ExcelDateTime::new(serial, ExcelDateTimeType::DateTime, epoch_1904).to_ymd_hms_milli();
    let mut text = if date {
        format!("{y:04}-{m:02}-{d:02}")
    } else {
        String::new()
    };
    if time {
        if date {
            text.push(' ');
        }
        let hour = if format.to_ascii_lowercase().contains("[h]") {
            (serial * 24.).floor() as u32
        } else {
            u32::from(h)
        };
        text.push_str(&format!("{hour:02}:{min:02}"));
        if code.contains('s') {
            text.push_str(&format!(":{s:02}"));
        }
    }
    Some(text)
}

fn finish_sheet(
    sheet: &mut PreviewSheet,
    strings: &HashMap<u32, String>,
    styles: &[PreviewCellStyle],
    epoch_1904: bool,
) -> Result<usize, String> {
    let mut bytes = 0;
    let mut cells = Vec::with_capacity(sheet.cells.len());
    for mut cell in std::mem::take(&mut sheet.cells) {
        if cell.row >= sheet.preview_row_count as u32
            || cell.column >= sheet.preview_column_count as u32
        {
            continue;
        }
        let id = cell.style.unwrap_or(0);
        if let Some(style) = styles.get(id as usize) {
            sheet.styles.entry(id).or_insert_with(|| style.clone());
        }
        let mut kind = match cell.data_type.as_str() {
            "s" => {
                let s = cell
                    .value
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .and_then(|i| strings.get(&i))
                    .ok_or("Invalid XLSX string reference.")?;
                cell.value = s.clone();
                "string"
            }
            "str" | "inlineStr" => "string",
            "b" => {
                cell.display = Some(
                    if cell.value == "1" || cell.value.eq_ignore_ascii_case("true") {
                        "TRUE"
                    } else {
                        "FALSE"
                    }
                    .into(),
                );
                "boolean"
            }
            "d" => "date",
            "e" => "error",
            _ if cell.value.is_empty() => "empty",
            _ => "number",
        };
        if kind == "number" {
            if let Some(format) = sheet
                .styles
                .get(&id)
                .and_then(|s| s.number_format.as_deref())
            {
                if let Some(display) = date_value(&cell.value, format, epoch_1904) {
                    cell.display = Some(display);
                    kind = "date";
                }
            }
        }
        cell.data_type = kind.into();
        bytes += cell.value.len() + cell.formula.as_ref().map_or(0, String::len);
        if bytes > TEXT_LIMIT {
            shorter_window(
                sheet,
                (sheet.start_row + cell.row, sheet.start_column + cell.column),
            )?;
            break;
        }
        cells.push(cell);
    }
    cells.retain(|c| {
        c.row < sheet.preview_row_count as u32 && c.column < sheet.preview_column_count as u32
    });
    sheet.cells = cells;
    sheet.merged_ranges.retain_mut(|range| {
        range.end_row = range
            .end_row
            .min(sheet.preview_row_count.saturating_sub(1) as u32);
        range.end_column = range
            .end_column
            .min(sheet.preview_column_count.saturating_sub(1) as u32);
        range.start_row <= range.end_row && range.start_column <= range.end_column
    });
    sheet.truncated = sheet.preview_row_count < sheet.row_count
        || sheet.preview_column_count < sheet.column_count;
    Ok(bytes)
}

pub fn preview_xlsx(
    reader: impl Read + Seek,
    window: Option<[u32; 3]>,
) -> Result<StructuredPreview, String> {
    let mut zip = ZipArchive::new(reader).map_err(|e| format!("XLSX open failed: {e}"))?;
    if zip.len() > 16384 {
        return Err("XLSX has too many parts.".into());
    }
    let mut parts = HashSet::new();
    let mut expanded = 0u64;
    for i in 0..zip.len() {
        let part = zip.by_index_raw(i).map_err(|e| e.to_string())?;
        let path = part.name().map_err(|e| e.to_string())?;
        if path.ends_with(".xml") || path.ends_with(".rels") {
            expanded = expanded.saturating_add(part.size());
            if expanded > XML_LIMIT {
                return Err("Expanded XLSX exceeds the preview budget.".into());
            }
            if !parts.insert(path.to_string()) {
                return Err("Ambiguous XLSX part.".into());
            }
        }
    }
    let book = book(&mut zip)?;
    let styles = styles(&mut zip, &parts)?;
    if window.is_some_and(|[i, r, c]| i as usize >= book.tabs.len() || r >= ROWS || c >= COLS) {
        return Err("Invalid XLSX window.".into());
    }
    let mut sheets = Vec::with_capacity(book.tabs.len());
    let mut needed = HashSet::new();
    let mut remaining = CELL_LIMIT;
    let mut bytes = 0;
    for (index, (name, id, hidden)) in book.tabs.into_iter().enumerate() {
        let mut sheet = PreviewSheet {
            name,
            index,
            hidden,
            ..Default::default()
        };
        let selected = window.map_or(
            index < WORKBOOK_MAX_SHEETS && remaining > 0 && bytes < TEXT_LIMIT,
            |[i, _, _]| i as usize == index,
        );
        if selected {
            let [_, row, col] = window.unwrap_or_default();
            read_sheet(&mut zip, &book.paths[&id], &mut sheet, (row, col))?;
            let size: usize = sheet
                .cells
                .iter()
                .map(|c| c.value.len() + c.formula.as_ref().map_or(0, String::len))
                .sum();
            if (sheet.cells.len() > remaining || bytes + size > TEXT_LIMIT) && !sheets.is_empty() {
                sheet = PreviewSheet {
                    name: sheet.name,
                    index,
                    hidden,
                    ..Default::default()
                };
                remaining = 0;
            } else {
                remaining = remaining.saturating_sub(sheet.cells.len());
                bytes += size;
                needed.extend(
                    sheet
                        .cells
                        .iter()
                        .filter(|c| c.data_type == "s")
                        .filter_map(|c| c.value.trim().parse::<u32>().ok()),
                );
            }
        }
        sheets.push(sheet);
    }
    let strings = shared_strings(&mut zip, &needed)?;
    let mut truncated = false;
    let mut output = 0;
    for sheet in &mut sheets {
        if sheet.loaded {
            if output >= TEXT_LIMIT {
                sheet.loaded = false;
                sheet.cells.clear();
            } else {
                output += finish_sheet(sheet, &strings, &styles, book.epoch_1904)?;
            }
        }
        truncated |= !sheet.loaded || sheet.truncated;
    }
    Ok(StructuredPreview::Workbook {
        sheets,
        limits: WorkbookPreviewLimits::default(),
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;
    use std::path::Path;
    use tempfile::tempdir;
    use zip::write::FileOptions;

    fn write_entry<W: Write + std::io::Seek>(
        zip: &mut zip::ZipWriter<W>,
        name: &str,
        value: &[u8],
    ) {
        zip.start_file(name, FileOptions::<()>::default()).unwrap();
        zip.write_all(value).unwrap();
    }

    fn write_xlsx(path: &Path) {
        let file = fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        write_entry(
            &mut zip,
            "[Content_Types].xml",
            br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
<Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/>
</Types>"#,
        );
        write_entry(
            &mut zip,
            "_rels/.rels",
            br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#,
        );
        write_entry(
            &mut zip,
            "xl/_rels/workbook.xml.rels",
            br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/>
</Relationships>"#,
        );
        write_entry(
            &mut zip,
            "xl/workbook.xml",
            br#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#,
        );
        write_entry(
            &mut zip,
            "xl/sharedStrings.xml",
            br#"<sst xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" count="2" uniqueCount="2">
<si><r><t>Na</t></r><r><t>me</t></r></si><si><t>Total</t></si>
</sst>"#,
        );
        write_entry(
            &mut zip,
            "xl/styles.xml",
            br#"<styleSheet>
<fonts><font/><font><b/><color rgb="FF336699"/></font></fonts>
<cellXfs><xf/><xf fontId="1" numFmtId="14"><alignment horizontal="right"/></xf></cellXfs>
</styleSheet>"#,
        );
        write_entry(
            &mut zip,
            "xl/worksheets/sheet1.xml",
            br#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<dimension ref="A1:B3"/>
<cols><col min="2" max="2" width="18"/></cols>
<sheetData>
<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row>
<row r="2" ht="30"><c r="A2" t="str"><v>Q1</v></c><c r="B2"><f>1+2</f><v>3</v></c></row>
<row r="3"><c r="A3" s="1"><v>45292</v></c><c r="B3"><f t="shared" ref="B3:B4" si="900000000">A3+1</f></c></row>
<row r="4"><c r="B4"><f t="shared" si="900000000"/></c></row>
</sheetData>
<mergeCells count="1"><mergeCell ref="A1:B1"/></mergeCells>
</worksheet>"#,
        );
        zip.finish().unwrap();
    }

    fn write_truncated_xlsx(path: &Path) {
        let file = fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        write_entry(
            &mut zip,
            "[Content_Types].xml",
            br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
<Default Extension="xml" ContentType="application/xml"/>
<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
</Types>"#,
        );
        write_entry(
            &mut zip,
            "_rels/.rels",
            br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#,
        );
        write_entry(
            &mut zip,
            "xl/_rels/workbook.xml.rels",
            br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
</Relationships>"#,
        );
        write_entry(
            &mut zip,
            "xl/workbook.xml",
            br#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
<sheets><sheet name="Large" sheetId="1" r:id="rId1"/></sheets>
</workbook>"#,
        );
        write_entry(
            &mut zip,
            "xl/worksheets/sheet1.xml",
            br#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<dimension ref="A1:A501"/>
<sheetData>
<row r="1"><c r="A1"><v>1</v></c></row>
<row r="501"><c r="A501"><v>9</v></c></row>
</sheetData>
</worksheet>"#,
        );
        zip.finish().unwrap();
    }

    #[test]
    fn preview_xlsx_extracts_cells_formulas_and_merges() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sample.xlsx");
        write_xlsx(&path);

        let preview = preview_xlsx(fs::File::open(&path).unwrap(), None).unwrap();

        let StructuredPreview::Workbook {
            sheets, truncated, ..
        } = preview
        else {
            panic!("expected workbook preview");
        };
        assert!(!truncated);
        assert_eq!(sheets.len(), 1);
        assert_eq!(sheets[0].name, "Sheet1");
        assert!(sheets[0]
            .cells
            .iter()
            .any(|cell| cell.value == "Name" && cell.data_type == "string"));
        assert!(sheets[0]
            .cells
            .iter()
            .any(|cell| cell.formula.as_deref() == Some("1+2") && cell.value == "3"));
        assert_eq!(sheets[0].merged_ranges.len(), 1);
        assert_eq!(sheets[0].column_widths[&1], 18.);
        assert_eq!(sheets[0].row_heights[&1], 30.);
        assert_eq!(sheets[0].styles[&1].color.as_deref(), Some("#336699"));
        assert!(sheets[0]
            .cells
            .iter()
            .any(|cell| cell.display.as_deref() == Some("2024-01-01")));
        assert!(sheets[0]
            .cells
            .iter()
            .any(|cell| cell.formula.as_deref() == Some("A4+1")));
    }

    #[test]
    fn preview_xlsx_marks_large_sheets_truncated() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("large.xlsx");
        write_truncated_xlsx(&path);

        let preview = preview_xlsx(fs::File::open(&path).unwrap(), None).unwrap();

        let StructuredPreview::Workbook {
            sheets, truncated, ..
        } = preview
        else {
            panic!("expected workbook preview");
        };
        assert!(truncated);
        assert_eq!(sheets[0].row_count, 501);
        assert_eq!(sheets[0].preview_row_count, WORKBOOK_MAX_ROWS);
        assert!(sheets[0].truncated);
        assert!(sheets[0].cells.iter().any(|cell| cell.value == "1"));
        assert!(!sheets[0].cells.iter().any(|cell| cell.value == "9"));
        let StructuredPreview::Workbook { sheets, .. } =
            preview_xlsx(fs::File::open(&path).unwrap(), Some([0, 500, 0])).unwrap()
        else {
            panic!("expected workbook preview");
        };
        assert_eq!(sheets[0].start_row, 500);
        assert_eq!(sheets[0].cells[0].value, "9");
    }
}
