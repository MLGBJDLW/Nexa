use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek};
use std::path::{Component, Path, PathBuf};

use super::xml::{parse_xml, XmlNode, MAX_XML_BYTES};
use zip::ZipArchive;

use super::model::{
    PreviewAsset, PreviewBlock, PreviewInlineImage, PreviewListItem, PreviewParagraphFormat,
    PreviewRun, PreviewTableCell, PreviewTableRow, StructuredPreview,
};
use super::PreviewBuildOptions;

#[derive(Debug, Clone, Default)]
struct Relationship {
    target: String,
    target_mode: Option<String>,
    rel_type: String,
}

impl Relationship {
    fn is_internal(&self, suffix: &str) -> bool {
        self.rel_type.ends_with(suffix)
            && !self.target.contains(':')
            && !self.target.starts_with("//")
            && self
                .target_mode
                .as_deref()
                .is_none_or(|mode| mode.eq_ignore_ascii_case("Internal"))
    }
}

#[derive(Debug, Clone, Default)]
struct Numbering {
    num_to_format: HashMap<String, HashMap<u8, String>>,
}

#[derive(Debug, Default)]
struct DocxContext {
    relationships: HashMap<String, Relationship>,
    numbering: Numbering,
    styles: StyleSheet,
    even_odd: bool,
    part_prefix: String,
    image_parts: HashMap<String, String>,
    assets: HashMap<String, PreviewAsset>,
}

impl DocxContext {
    fn register_images(&mut self, source: &str) {
        for (id, rel) in &self.relationships {
            if rel.is_internal("/image") {
                self.image_parts.insert(
                    format!("{}{id}", self.part_prefix),
                    resolve_part_path(source, &rel.target),
                );
            }
        }
    }
}

#[derive(Debug, Default)]
struct StyleSheet {
    by_id: HashMap<String, XmlNode>,
    default_id: Option<String>,
    defaults: XmlNode,
}

#[derive(Debug, Default)]
struct ParsedParagraph {
    source: Option<u32>,
    runs: Vec<PreviewRun>,
    format: PreviewParagraphFormat,
    style: PreviewRun,
    alignment: Option<String>,
    heading_level: Option<u8>,
    list: Option<ListInfo>,
    page_before: bool,
    in_page_field: bool,
}

#[derive(Debug, Clone)]
struct ListInfo {
    ordered: bool,
    level: u8,
}

pub fn preview_docx(
    reader: impl Read + Seek,
    content_hash: &str,
    options: &PreviewBuildOptions,
) -> Result<StructuredPreview, String> {
    let mut archive = ZipArchive::new(reader).map_err(|e| e.to_string())?;
    let document_xml = read_zip_text(&mut archive, "word/document.xml")?;
    let mut document = parse_xml(&document_xml)?;
    assign_source_indices(&mut document, &mut 0, &mut 0, &mut 0);

    let rels = read_zip_text(&mut archive, "word/_rels/document.xml.rels")
        .ok()
        .map(|xml| parse_relationships(&xml))
        .transpose()?
        .unwrap_or_default();
    let numbering = read_zip_text(&mut archive, "word/numbering.xml")
        .ok()
        .map(|xml| parse_numbering(&xml))
        .transpose()?
        .unwrap_or_default();
    let styles = read_zip_text(&mut archive, "word/styles.xml")
        .ok()
        .map(|xml| parse_styles(&xml))
        .transpose()?
        .unwrap_or_default();

    let mut ctx = DocxContext {
        relationships: rels,
        numbering,
        styles,
        even_odd: read_zip_text(&mut archive, "word/settings.xml")
            .ok()
            .and_then(|xml| parse_xml(&xml).ok())
            .is_some_and(|root| {
                root.child("settings")
                    .and_then(|s| s.child("evenAndOddHeaders"))
                    .is_some_and(enabled)
            }),
        ..Default::default()
    };

    let body = document
        .child("document")
        .and_then(|node| node.child("body"))
        .or_else(|| document.child("body"))
        .ok_or_else(|| "DOCX missing word/document.xml body".to_string())?;
    ctx.register_images("word/document.xml");
    let mut blocks = parse_blocks(body, &ctx);
    append_page_parts(&mut archive, &mut blocks, &mut ctx);
    if options.inline_embedded_images {
        inline_image_assets(&mut archive, &blocks, &mut ctx);
    } else {
        extract_image_assets(&mut archive, content_hash, options, &blocks, &mut ctx)?;
    }
    if blocks.is_empty() {
        blocks.push(PreviewBlock::Unsupported {
            message: "No structured DOCX content was found.".to_string(),
        });
    }

    let mut assets: Vec<PreviewAsset> = ctx.assets.into_values().collect();
    assets.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(StructuredPreview::Document { blocks, assets })
}

fn read_zip_text<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
) -> Result<String, String> {
    let entry = archive
        .by_name(name)
        .map_err(|e| format!("zip entry {name} unavailable: {e}"))?;
    if entry.size() > MAX_XML_BYTES as u64 {
        return Err(format!("zip entry {name} exceeds the XML preview budget"));
    }
    let mut xml = String::new();
    entry
        .take(MAX_XML_BYTES as u64 + 1)
        .read_to_string(&mut xml)
        .map_err(|e| format!("zip entry {name} read failed: {e}"))?;
    if xml.len() > MAX_XML_BYTES {
        return Err(format!("zip entry {name} exceeds the XML preview budget"));
    }
    Ok(xml)
}

// Count source XML nodes before filtering empty or unsupported preview blocks.
// These identities must agree with indexing even when visible text is repeated.
fn assign_source_indices(node: &mut XmlNode, paragraph: &mut u32, table: &mut u32, row: &mut u32) {
    if node.name == "p" {
        *paragraph += 1;
        node.source_paragraph = Some(*paragraph);
    }
    if node.name == "tbl" {
        *table += 1;
        node.source_table = Some(*table);
        let mut local_row = 0;
        for child in &mut node.children {
            assign_source_indices(child, paragraph, table, &mut local_row);
        }
    } else {
        if node.name == "tr" {
            *row += 1;
            node.source_row = Some(*row);
        }
        for child in &mut node.children {
            assign_source_indices(child, paragraph, table, row);
        }
    }
}

fn parse_relationships(xml: &str) -> Result<HashMap<String, Relationship>, String> {
    let root = parse_xml(xml)?;
    let mut rels = HashMap::new();
    for rel in descendants_named(&root, "Relationship") {
        let Some(id) = rel.attr("Id").or_else(|| rel.attr("id")) else {
            continue;
        };
        rels.insert(
            id.to_string(),
            Relationship {
                target: rel.attr("Target").unwrap_or_default().to_string(),
                target_mode: rel.attr("TargetMode").map(str::to_string),
                rel_type: rel.attr("Type").unwrap_or_default().to_string(),
            },
        );
    }
    Ok(rels)
}

fn enabled(node: &XmlNode) -> bool {
    !matches!(node.attr("val"), Some("0" | "off" | "false" | "none"))
}

fn value<'a>(parent: &'a XmlNode, tag: &str) -> Option<&'a str> {
    parent.child(tag)?.attr("val")
}

fn parse_styles(xml: &str) -> Result<StyleSheet, String> {
    let mut sheet = StyleSheet::default();
    for root in parse_xml(xml)?.children {
        for style in root.children {
            if style.name == "docDefaults" {
                sheet.defaults = style;
            } else if let Some(id) = style.attr("styleId") {
                if style.attr("type") == Some("paragraph")
                    && matches!(style.attr("default"), Some("1" | "true"))
                {
                    sheet.default_id = Some(id.to_owned());
                }
                sheet.by_id.insert(id.to_owned(), style);
            }
        }
    }
    Ok(sheet)
}

impl StyleSheet {
    fn chain(&self, id: &str) -> Vec<&XmlNode> {
        let mut chain: Vec<&XmlNode> = Vec::new();
        let mut current = self.by_id.get(id);
        while let Some(style) = current {
            if chain.len() >= 32 || chain.iter().any(|&prior| std::ptr::eq(prior, style)) {
                break;
            }
            chain.push(style);
            current = value(style, "basedOn").and_then(|key| self.by_id.get(key));
        }
        chain.reverse();
        chain
    }
}

fn parse_numbering(xml: &str) -> Result<Numbering, String> {
    let root = parse_xml(xml)?;
    let mut abstract_formats = HashMap::new();
    for abstract_num in descendants_named(&root, "abstractNum") {
        let Some(abstract_id) = abstract_num.attr("abstractNumId") else {
            continue;
        };
        let formats: HashMap<u8, String> = abstract_num
            .children_named("lvl")
            .filter_map(|lvl| {
                Some((
                    lvl.attr("ilvl").unwrap_or("0").parse().ok()?,
                    value(lvl, "numFmt")?.to_owned(),
                ))
            })
            .collect();
        abstract_formats.insert(abstract_id, formats);
    }

    let mut num_to_format = HashMap::new();
    for num in descendants_named(&root, "num") {
        let Some(num_id) = num.attr("numId") else {
            continue;
        };
        let Some(abstract_id) = num.child("abstractNumId").and_then(|node| node.attr("val")) else {
            continue;
        };
        if let Some(fmt) = abstract_formats.get(abstract_id) {
            num_to_format.insert(num_id.to_string(), fmt.clone());
        }
    }

    Ok(Numbering { num_to_format })
}

fn descendants_named<'a>(node: &'a XmlNode, name: &'a str) -> Vec<&'a XmlNode> {
    let mut out = Vec::new();
    collect_descendants_named(node, name, &mut out);
    out
}

fn collect_descendants_named<'a>(node: &'a XmlNode, name: &str, out: &mut Vec<&'a XmlNode>) {
    if node.name == name {
        out.push(node);
    }
    // A text box is parsed as a separate flow. Descending into it here
    // would recursively duplicate nested shapes, their images and text.
    if node.name == "txbxContent" {
        return;
    }
    for child in &node.children {
        collect_descendants_named(child, name, out);
    }
}

fn append_page_parts<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    blocks: &mut Vec<PreviewBlock>,
    ctx: &mut DocxContext,
) {
    // Relationship IDs are local to each part. Only expand explicit, internal
    // header/footer references and never give them body paragraph identities.
    let mut seen = HashSet::new();
    let mut parts = Vec::new();
    for block in blocks.iter() {
        let PreviewBlock::WordSection {
            parts: references, ..
        } = block
        else {
            continue;
        };
        for (key, id) in references {
            let Some(rel) = ctx.relationships.get(id) else {
                continue;
            };
            let header = key.starts_with("header");
            if rel.is_internal(if header { "/header" } else { "/footer" })
                && seen.insert(id.clone())
            {
                parts.push((
                    id.clone(),
                    resolve_part_path("word/document.xml", &rel.target),
                    header,
                ));
            }
        }
    }
    let mut remaining = MAX_XML_BYTES as u64;
    for (index, (id, part, header)) in parts.into_iter().enumerate() {
        let Some((dir, name)) = part.rsplit_once('/') else {
            continue;
        };
        let mut read = |path: &str| {
            let size = archive.by_name(path).ok()?.size();
            remaining = remaining.checked_sub(size)?;
            read_zip_text(archive, path).ok()
        };
        let Some(mut root) = read(&part).and_then(|text| parse_xml(&text).ok()) else {
            continue;
        };
        assign_source_indices(&mut root, &mut 0, &mut 0, &mut 0);
        let Some(content) = root.child(if header { "hdr" } else { "ftr" }) else {
            continue;
        };
        ctx.part_prefix = format!("part-{index}:");
        ctx.relationships = read(&format!("{dir}/_rels/{name}.rels"))
            .and_then(|text| parse_relationships(&text).ok())
            .unwrap_or_default();
        ctx.register_images(&part);
        blocks.push(PreviewBlock::WordPart {
            id,
            part,
            blocks: parse_blocks(content, ctx),
        });
    }
}

fn image_ids(blocks: &[PreviewBlock]) -> Vec<&str> {
    fn images<'a>(runs: &'a [PreviewRun], ids: &mut Vec<&'a str>) {
        ids.extend(
            runs.iter()
                .filter_map(|r| r.inline_image.as_ref().map(|img| img.asset_id.as_str())),
        );
    }
    fn visit<'a>(blocks: &'a [PreviewBlock], ids: &mut Vec<&'a str>) {
        for block in blocks {
            match block {
                PreviewBlock::Image { asset_id, .. } => ids.push(asset_id),
                PreviewBlock::Paragraph { runs, .. } | PreviewBlock::Heading { runs, .. } => {
                    images(runs, ids)
                }
                PreviewBlock::List { items, .. } => {
                    for item in items {
                        images(&item.runs, ids);
                    }
                }
                PreviewBlock::WordPart { blocks, .. } => visit(blocks, ids),
                PreviewBlock::Table { rows, .. } => {
                    for cell in rows.iter().flat_map(|row| &row.cells) {
                        visit(&cell.blocks, ids);
                    }
                }
                _ => {}
            }
        }
    }
    let mut ids = Vec::new();
    visit(blocks, &mut ids);
    let mut seen = HashSet::new();
    ids.retain(|id| seen.insert(*id));
    ids
}

/// A paired preview carries its images in the authorized response. No filesystem
/// path or reusable capability leaves the host. Keep the aggregate raw bytes
/// within the same 8 MiB budget as a single remote file-data response.
fn inline_image_assets<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    blocks: &[PreviewBlock],
    ctx: &mut DocxContext,
) {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let mut remaining = 8 * 1024 * 1024_u64;
    for id in image_ids(blocks) {
        let Some(part) = ctx.image_parts.get(id) else {
            continue;
        };
        let Ok(entry) = archive.by_name(part) else {
            continue;
        };
        if entry.size() > remaining || entry.size() == 0 {
            continue;
        }
        let mut bytes = Vec::new();
        let read = entry.take(remaining + 1).read_to_end(&mut bytes);
        let size = bytes.len() as u64;
        if size > remaining {
            break;
        }
        remaining -= size;
        if read.is_err() {
            continue;
        }
        let Some(mime) = crate::managed_assets::detect_image_media_type(&bytes) else {
            continue;
        };
        ctx.assets.insert(
            id.to_owned(),
            PreviewAsset {
                id: id.to_owned(),
                kind: "image".into(),
                mime_type: mime.into(),
                path: format!("data:{mime};base64,{}", STANDARD.encode(bytes)),
                width: None,
                height: None,
            },
        );
    }
}

fn extract_image_assets<R: Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    content_hash: &str,
    options: &PreviewBuildOptions,
    blocks: &[PreviewBlock],
    ctx: &mut DocxContext,
) -> Result<(), String> {
    let Some(cache_root) = options.asset_cache_dir.as_ref() else {
        return Ok(());
    };
    let asset_dir = cache_root.join(content_hash);
    fs::create_dir_all(&asset_dir).map_err(|e| e.to_string())?;

    let mut remaining = 64 * 1024 * 1024_u64;
    for (index, rid) in image_ids(blocks).into_iter().enumerate() {
        let Some(part) = ctx.image_parts.get(rid) else {
            continue;
        };
        let Ok(entry) = archive.by_name(part) else {
            continue;
        };
        if entry.size() == 0 || entry.size() > remaining {
            continue;
        }
        let mut bytes = Vec::new();
        let read = entry.take(remaining + 1).read_to_end(&mut bytes);
        remaining = remaining.saturating_sub(bytes.len() as u64);
        if read.is_err() {
            continue;
        }
        let Some(mime_type) = crate::managed_assets::detect_image_media_type(&bytes) else {
            continue;
        };
        let extension = mime_type.trim_start_matches("image/");
        let out_path = asset_dir.join(format!("word-{index}.{extension}"));
        fs::write(&out_path, &bytes).map_err(|e| e.to_string())?;
        ctx.assets.insert(
            rid.to_owned(),
            PreviewAsset {
                id: rid.to_owned(),
                kind: "image".to_string(),
                mime_type: mime_type.into(),
                path: out_path.to_string_lossy().to_string(),
                width: None,
                height: None,
            },
        );
    }
    Ok(())
}

fn resolve_part_path(base_part: &str, target: &str) -> String {
    if target.starts_with('/') {
        return target.trim_start_matches('/').replace('\\', "/");
    }
    let mut base = PathBuf::from(base_part.replace('\\', "/"));
    base.pop();
    base.push(target);
    normalize_zip_path(&base)
}

fn normalize_zip_path(path: &Path) -> String {
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().to_string()),
            Component::ParentDir => {
                parts.pop();
            }
            _ => {}
        }
    }
    parts.join("/")
}

// Descend through content controls, accepted changes and supported Word
// containers, never into unrelated XML, deleted text or both compatibility
// alternatives. In particular, a nested table must not contribute parent rows.
fn flow_children(node: &XmlNode) -> Vec<&XmlNode> {
    fn visit<'a>(parent: &'a XmlNode, out: &mut Vec<&'a XmlNode>) {
        for child in &parent.children {
            match child.name.as_str() {
                "sdt" => {
                    if let Some(content) = child.child("sdtContent") {
                        visit(content, out);
                    }
                }
                "AlternateContent" => {
                    if let Some(choice) = child.child("Choice").or_else(|| child.child("Fallback"))
                    {
                        visit(choice, out);
                    }
                }
                "ins" | "moveTo" | "customXml" | "smartTag" => visit(child, out),
                "del" | "moveFrom" => {}
                _ => out.push(child),
            }
        }
    }
    let mut out = Vec::new();
    visit(node, &mut out);
    out
}

fn word_section(node: &XmlNode, ctx: &DocxContext) -> PreviewBlock {
    let mut parts = std::collections::BTreeMap::new();
    for reference in &node.children {
        let part = match reference.name.as_str() {
            "headerReference" => "header",
            "footerReference" => "footer",
            _ => continue,
        };
        let variant = reference.attr("type").unwrap_or("default");
        if let Some(id) = reference
            .attr("id")
            .filter(|_| matches!(variant, "default" | "first" | "even"))
        {
            parts.insert(format!("{part}:{variant}"), id.into());
        }
    }
    let size = node.child("pgSz");
    PreviewBlock::WordSection {
        parts,
        title_page: node.child("titlePg").is_some_and(enabled),
        even_odd: ctx.even_odd,
        continuous: matches!(value(node, "type"), Some("continuous" | "nextColumn")),
        width: size.and_then(|n| n.attr("w")?.parse().ok()),
        height: size.and_then(|n| n.attr("h")?.parse().ok()),
        margins: node.child("pgMar").map(|m| {
            ["top", "right", "bottom", "left"].map(|side| {
                m.attr(side)
                    .and_then(|raw| raw.parse().ok())
                    .unwrap_or(1440)
            })
        }),
    }
}

fn parse_blocks(parent: &XmlNode, ctx: &DocxContext) -> Vec<PreviewBlock> {
    let mut blocks = Vec::new();
    for child in flow_children(parent) {
        match child.name.as_str() {
            "p" => {
                parse_paragraph(child, ctx, &mut blocks);
                if parent.name == "body" {
                    if let Some(section) = child.child("pPr").and_then(|p| p.child("sectPr")) {
                        blocks.push(word_section(section, ctx));
                    }
                }
            }
            "sectPr" if parent.name == "body" => blocks.push(word_section(child, ctx)),
            "tbl" => blocks.push(parse_table(child, ctx)),
            _ => {}
        }
    }
    blocks
}

impl ParsedParagraph {
    fn flush(&mut self, blocks: &mut Vec<PreviewBlock>) {
        let runs = std::mem::take(&mut self.runs);
        if !runs
            .iter()
            .any(|r| !r.text.trim().is_empty() || r.page_field.is_some())
        {
            // Retain standalone image blocks for older clients and click targets.
            for image in runs.into_iter().filter_map(|run| run.inline_image) {
                blocks.push(PreviewBlock::Image {
                    asset_id: image.asset_id,
                    width: image.width,
                    alt: image.alt,
                    source_paragraph: self.source,
                    alignment: self.alignment.clone(),
                });
            }
            return;
        }
        let format =
            (self.format != PreviewParagraphFormat::default()).then(|| self.format.clone());
        let source_paragraph = self.source;
        let alignment = self.alignment.clone();
        if let Some(list) = self.list.take() {
            let item = PreviewListItem {
                source_paragraph,
                runs,
                format,
            };
            if let Some(PreviewBlock::List {
                ordered,
                level,
                items,
            }) = blocks.last_mut()
            {
                if *ordered == list.ordered && *level == list.level {
                    items.push(item);
                    return;
                }
            }
            blocks.push(PreviewBlock::List {
                ordered: list.ordered,
                level: list.level,
                items: vec![item],
            });
        } else if let Some(level) = self.heading_level {
            blocks.push(PreviewBlock::Heading {
                source_paragraph,
                level,
                format,
                runs,
                alignment,
            });
        } else {
            blocks.push(PreviewBlock::Paragraph {
                extracted_lines: None,
                source_paragraph,
                format,
                runs,
                alignment,
            });
        }
    }

    fn apply(&mut self, ppr: &XmlNode, ctx: &DocxContext) {
        if let Some(alignment) = value(ppr, "jc") {
            self.alignment = Some(alignment.to_owned());
        }
        if let Some(outline) = value(ppr, "outlineLvl").and_then(|v| v.parse::<u8>().ok()) {
            self.heading_level = (outline < 6).then(|| outline + 1);
        }
        if let Some(page) = ppr.child("pageBreakBefore") {
            self.page_before = enabled(page);
        }
        if ppr.child("numPr").is_some() {
            self.list = parse_list_info(ppr, ctx);
        }
        let f = &mut self.format;
        if let Some(spacing) = ppr.child("spacing") {
            f.before = spacing
                .attr("before")
                .and_then(|v| v.parse().ok())
                .or(f.before);
            f.after = spacing
                .attr("after")
                .and_then(|v| v.parse().ok())
                .or(f.after);
            f.line = spacing.attr("line").and_then(|v| v.parse().ok()).or(f.line);
            if let Some(rule) = spacing.attr("lineRule") {
                f.line_rule = Some(rule.to_owned());
            }
        }
        if let Some(indent) = ppr.child("ind") {
            f.left = indent
                .attr("start")
                .or_else(|| indent.attr("left"))
                .and_then(|v| v.parse().ok())
                .or(f.left);
            f.right = indent
                .attr("end")
                .or_else(|| indent.attr("right"))
                .and_then(|v| v.parse().ok())
                .or(f.right);
            f.first_line = indent
                .attr("hanging")
                .and_then(|v| v.parse::<i32>().ok()?.checked_neg())
                .or_else(|| indent.attr("firstLine").and_then(|v| v.parse().ok()))
                .or(f.first_line);
        }
    }
}

fn parse_paragraph(node: &XmlNode, ctx: &DocxContext, blocks: &mut Vec<PreviewBlock>) {
    let mut paragraph = ParsedParagraph {
        source: node.source_paragraph,
        ..Default::default()
    };
    let defaults = &ctx.styles.defaults;
    if let Some(defaults) = defaults.child("pPrDefault").and_then(|n| n.child("pPr")) {
        paragraph.apply(defaults, ctx);
    }
    if let Some(defaults) = defaults.child("rPrDefault").and_then(|n| n.child("rPr")) {
        apply_run_style(&mut paragraph.style, defaults);
    }
    let ppr = node.child("pPr");
    let id = ppr
        .and_then(|p| value(p, "pStyle"))
        .or(ctx.styles.default_id.as_deref());
    if let Some(id) = id {
        for layer in ctx.styles.chain(id) {
            paragraph.heading_level = value(layer, "name")
                .and_then(heading_level_for)
                .or(paragraph.heading_level);
            if let Some(props) = layer.child("pPr") {
                paragraph.apply(props, ctx);
            }
            if let Some(props) = layer.child("rPr") {
                apply_run_style(&mut paragraph.style, props);
            }
        }
        paragraph.heading_level = paragraph.heading_level.or_else(|| heading_level_for(id));
    }
    if let Some(ppr) = ppr {
        paragraph.apply(ppr, ctx);
    }
    if paragraph.page_before
        && !blocks.is_empty()
        && !matches!(blocks.last(), Some(PreviewBlock::PageBreak))
    {
        blocks.push(PreviewBlock::PageBreak);
    }
    collect_runs(node, ctx, None, &mut paragraph, blocks);
    paragraph.flush(blocks);
}

fn heading_level_for(name: &str) -> Option<u8> {
    let compact = name.to_ascii_lowercase().replace(' ', "");
    if matches!(compact.as_str(), "title" | "标题") {
        return Some(1);
    }
    compact
        .strip_prefix("heading")
        .or_else(|| compact.strip_prefix("标题"))
        .and_then(|n| n.parse::<u8>().ok())
        .filter(|n| (1..=6).contains(n))
}

fn parse_list_info(ppr: &XmlNode, ctx: &DocxContext) -> Option<ListInfo> {
    let num_pr = ppr.child("numPr")?;
    let num_id = value(num_pr, "numId")?;
    if num_id == "0" {
        return None;
    }
    let level = value(num_pr, "ilvl")
        .and_then(|v| v.parse::<u8>().ok())
        .unwrap_or(0)
        .min(8);
    let fmt = ctx
        .numbering
        .num_to_format
        .get(num_id)
        .and_then(|levels| levels.get(&level).or_else(|| levels.get(&0)))
        .map(String::as_str)
        .unwrap_or("bullet");
    (fmt != "none").then_some(ListInfo {
        ordered: fmt != "bullet",
        level,
    })
}

fn collect_runs(
    parent: &XmlNode,
    ctx: &DocxContext,
    hyperlink: Option<&str>,
    paragraph: &mut ParsedParagraph,
    blocks: &mut Vec<PreviewBlock>,
) {
    for node in flow_children(parent) {
        if node.name == "fldSimple" {
            if let Some(field) = node.attr("instr").and_then(page_field) {
                paragraph.runs.push(PreviewRun {
                    page_field: Some(field.to_owned()),
                    ..paragraph.style.clone()
                });
            } else {
                collect_runs(node, ctx, hyperlink, paragraph, blocks);
            }
            continue;
        }
        if node.name == "hyperlink" {
            let href = node
                .attr("id")
                .and_then(|id| ctx.relationships.get(id))
                .filter(|rel| {
                    rel.rel_type.ends_with("/hyperlink")
                        && rel.target_mode.as_deref() == Some("External")
                        && rel.target.len() <= 8192
                        && (rel.target.starts_with("https://") || rel.target.starts_with("http://"))
                })
                .map(|rel| rel.target.as_str());
            collect_runs(node, ctx, href, paragraph, blocks);
            continue;
        }
        if node.name != "r" {
            continue;
        }
        let mut run = paragraph.style.clone();
        if let Some(props) = node.child("rPr") {
            if let Some(id) = value(props, "rStyle") {
                for layer in ctx.styles.chain(id) {
                    if let Some(props) = layer.child("rPr") {
                        apply_run_style(&mut run, props);
                    }
                }
            }
            apply_run_style(&mut run, props);
        }
        run.hyperlink = hyperlink.map(str::to_owned);
        let emit = |run: &mut PreviewRun, p: &mut ParsedParagraph| {
            if !run.text.is_empty() {
                let text = std::mem::take(&mut run.text);
                p.runs.push(PreviewRun {
                    text,
                    ..run.clone()
                });
            }
        };
        for child in flow_children(node) {
            match child.name.as_str() {
                "instrText" if !ctx.part_prefix.is_empty() => {
                    if let Some(field) = page_field(&child.text) {
                        emit(&mut run, paragraph);
                        paragraph.runs.push(PreviewRun {
                            page_field: Some(field.to_owned()),
                            ..run.clone()
                        });
                        paragraph.in_page_field = true;
                    }
                }
                "fldChar" if child.attr("fldCharType") == Some("end") => {
                    paragraph.in_page_field = false
                }
                "t" if !paragraph.in_page_field => run.text.push_str(&child.text),
                "tab" | "ptab" => run.text.push('\t'),
                "softHyphen" => run.text.push('\u{ad}'),
                "noBreakHyphen" => run.text.push('\u{2011}'),
                "br" if child.attr("type") == Some("page") => {
                    emit(&mut run, paragraph);
                    paragraph.flush(blocks);
                    blocks.push(PreviewBlock::PageBreak);
                }
                "lastRenderedPageBreak" => {
                    emit(&mut run, paragraph);
                    paragraph.flush(blocks);
                    if !blocks.is_empty() && !matches!(blocks.last(), Some(PreviewBlock::PageBreak))
                    {
                        blocks.push(PreviewBlock::PageBreak);
                    }
                }
                "cr" | "br" => run.text.push('\n'),
                "drawing" | "pict" | "object" => {
                    let images = inline_images(child, ctx);
                    let boxes = descendants_named(child, "txbxContent");
                    if images.is_empty() && boxes.is_empty() {
                        continue;
                    }
                    emit(&mut run, paragraph);
                    paragraph
                        .runs
                        .extend(images.into_iter().map(|image| PreviewRun {
                            inline_image: Some(Box::new(image)),
                            ..Default::default()
                        }));
                    if !boxes.is_empty() {
                        paragraph.flush(blocks);
                    }
                    for content in boxes {
                        blocks.extend(parse_blocks(content, ctx));
                    }
                }
                _ => {}
            }
        }
        if !run.text.is_empty() {
            paragraph.runs.push(run);
        }
    }
}

fn color(raw: &str) -> Option<String> {
    (raw.len() == 6 && raw.bytes().all(|c| c.is_ascii_hexdigit())).then(|| format!("#{raw}"))
}

fn apply_run_style(style: &mut PreviewRun, props: &XmlNode) {
    if let Some(b) = props.child("b") {
        style.bold = enabled(b);
    }
    if let Some(i) = props.child("i") {
        style.italic = enabled(i);
    }
    if let Some(u) = props.child("u") {
        style.underline = enabled(u);
    }
    if let Some(strike) = props.child("strike").or_else(|| props.child("dstrike")) {
        style.strike = enabled(strike);
    }
    if let Some(c) = value(props, "color") {
        style.color = color(c);
    }
    if let Some(bg) = props.child("shd").and_then(|n| n.attr("fill")) {
        style.background_color = color(bg);
    }
    if let Some(h) = value(props, "highlight") {
        style.background_color = (h != "none" && h.len() <= 16).then(|| h.to_owned());
    }
    if let Some(vert) = value(props, "vertAlign") {
        style.vertical_align = matches!(vert, "superscript" | "subscript").then(|| vert.to_owned());
    }
    if let Some(font) = props.child("rFonts").and_then(|f| {
        f.attr("ascii")
            .or_else(|| f.attr("eastAsia"))
            .or_else(|| f.attr("hAnsi"))
    }) {
        if font.len() <= 128 {
            style.font_family = Some(font.to_owned());
        }
    }
    if let Some(size) = value(props, "sz").and_then(|v| v.parse::<u16>().ok()) {
        style.font_points = Some(f32::from(size.clamp(2, 3276)) / 2.0);
        style.font_size = Some(
            match size / 2 {
                0..=10 => "small",
                11..=13 => "normal",
                14..=18 => "large",
                _ => "xlarge",
            }
            .to_owned(),
        );
    }
}

fn page_field(instruction: &str) -> Option<&'static str> {
    match instruction.split_whitespace().next()? {
        "PAGE" => Some("PAGE"),
        "NUMPAGES" => Some("NUMPAGES"),
        _ => None,
    }
}

fn inline_images(node: &XmlNode, ctx: &DocxContext) -> Vec<PreviewInlineImage> {
    let alt = descendants_named(node, "docPr")
        .into_iter()
        .chain(descendants_named(node, "cNvPr"))
        .find_map(|n| n.attr("descr").or_else(|| n.attr("title")))
        .filter(|s| !s.is_empty() && s.len() <= 2048);
    let width = descendants_named(node, "extent")
        .into_iter()
        .find_map(|n| n.attr("cx")?.parse::<u32>().ok())
        .map(|emu| emu / 9525)
        .filter(|px| *px > 0);
    descendants_named(node, "blip")
        .into_iter()
        .filter_map(|n| n.attr("embed"))
        .chain(
            descendants_named(node, "imagedata")
                .into_iter()
                .filter_map(|n| n.attr("id")),
        )
        .filter_map(|id| {
            let asset_id = format!("{}{id}", ctx.part_prefix);
            ctx.image_parts
                .contains_key(&asset_id)
                .then(|| PreviewInlineImage {
                    asset_id,
                    width,
                    alt: alt.map(str::to_owned),
                })
        })
        .collect()
}

fn parse_table(node: &XmlNode, ctx: &DocxContext) -> PreviewBlock {
    let columns = node
        .child("tblGrid")
        .map(|grid| {
            grid.children_named("gridCol")
                .map(|column| column.attr("w").and_then(|v| v.parse().ok()).unwrap_or(0))
                .collect()
        })
        .unwrap_or_default();
    let mut rows: Vec<PreviewTableRow> = Vec::new();
    // Match continuations against the previous row by grid column AND span.
    // Drop the continuation cell only if its content has an actual owner.
    let mut above: HashMap<(u32, u32), (usize, usize)> = HashMap::new();
    for row in flow_children(node).into_iter().filter(|n| n.name == "tr") {
        let tr_pr = row.child("trPr");
        let mut cells: Vec<PreviewTableCell> = Vec::new();
        let mut next = HashMap::new();
        let mut column: u32 = tr_pr
            .and_then(|n| value(n, "gridBefore")?.parse().ok())
            .unwrap_or(0);
        for cell in flow_children(row).into_iter().filter(|n| n.name == "tc") {
            let props = cell.child("tcPr");
            let span = props
                .and_then(|n| value(n, "gridSpan")?.parse::<u32>().ok())
                .unwrap_or(1)
                .clamp(1, 1000);
            let position = (column, span);
            column = column.saturating_add(span);
            let blocks = parse_blocks(cell, ctx);
            if let Some(merge) = props.and_then(|n| n.child("vMerge")) {
                if merge.attr("val") == Some("restart") {
                    next.insert(position, (rows.len(), cells.len()));
                } else if let Some(&(r, c)) = above.get(&position) {
                    let origin = &mut rows[r].cells[c];
                    origin.row_span += 1;
                    origin.blocks.extend(blocks);
                    next.insert(position, (r, c));
                    continue;
                }
            }
            if props
                .and_then(|n| n.child("hMerge"))
                .is_some_and(|n| n.attr("val") != Some("restart"))
            {
                if let Some(left) = cells.last_mut() {
                    left.col_span = left.col_span.saturating_add(span);
                    left.blocks.extend(blocks);
                    continue;
                }
            }
            cells.push(PreviewTableCell {
                blocks,
                col_span: span,
                row_span: 1,
                fill: props.and_then(|n| color(n.child("shd")?.attr("fill")?)),
                vertical_align: props.and_then(|n| value(n, "vAlign")).map(str::to_owned),
            });
        }
        above = next;
        rows.push(PreviewTableRow {
            source_row: row.source_row,
            header: tr_pr
                .and_then(|n| n.child("tblHeader"))
                .is_some_and(enabled),
            cells,
        });
    }
    PreviewBlock::Table {
        rows,
        columns,
        source_table: node.source_table,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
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

    fn write_docx(path: &Path) {
        let file = fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        write_entry(&mut zip, "[Content_Types].xml", br#"<Types/>"#);
        write_entry(
            &mut zip,
            "word/_rels/document.xml.rels",
            br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rIdHyper" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com" TargetMode="External"/>
<Relationship Id="rIdImage" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png"/>
</Relationships>"#,
        );
        write_entry(
            &mut zip,
            "word/styles.xml",
            br#"<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/></w:style>
</w:styles>"#,
        );
        write_entry(
            &mut zip,
            "word/numbering.xml",
            br#"<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
<w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/></w:lvl></w:abstractNum>
<w:num w:numId="7"><w:abstractNumId w:val="1"/></w:num>
</w:numbering>"#,
        );
        write_entry(
            &mut zip,
            "word/document.xml",
            br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
<w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Executive Summary</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:b/><w:i/><w:u/><w:color w:val="FF0000"/></w:rPr><w:t>Important</w:t></w:r><w:hyperlink r:id="rIdHyper"><w:r><w:t> link</w:t></w:r></w:hyperlink></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="7"/></w:numPr></w:pPr><w:r><w:t>First item</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>Cell A</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Cell B</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:r><w:drawing><a:blip r:embed="rIdImage"/></w:drawing></w:r></w:p>
<w:p><w:r><w:br w:type="page"/></w:r></w:p>
</w:body></w:document>"#,
        );
        write_entry(&mut zip, "word/media/image1.png", b"\x89PNG\r\n\x1a\n");
        zip.finish().unwrap();
    }

    #[test]
    fn paired_docx_returns_only_its_referenced_images_without_reusable_file_paths() {
        use crate::{
            db::Database, portable_workspace::open_paired_file, sources::CreateSourceInput,
        };
        use base64::{engine::general_purpose::STANDARD, Engine};
        use image::{DynamicImage, Rgb, RgbImage};
        use std::io::Cursor;

        fn png(color: [u8; 3]) -> Vec<u8> {
            let mut cursor = Cursor::new(Vec::new());
            DynamicImage::ImageRgb8(RgbImage::from_pixel(1, 1, Rgb(color)))
                .write_to(&mut cursor, image::ImageFormat::Png)
                .unwrap();
            cursor.into_inner()
        }
        fn document(path: &Path, first: &[u8], second: &[u8]) {
            let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
            write_entry(&mut zip, "[Content_Types].xml", b"<Types/>");
            write_entry(&mut zip, "word/document.xml", br#"<w:document xmlns:w="urn:w" xmlns:a="urn:a" xmlns:r="urn:r"><w:body>
                <w:p><w:r><w:drawing><a:blip r:embed="one"/><a:blip r:embed="two"/><a:blip r:embed="external"/><a:blip r:embed="wrong-type"/><a:blip r:link="linked"/></w:drawing></w:r></w:p>
                <w:customXml><a:blip r:embed="unreferenced"/></w:customXml>
            </w:body></w:document>"#);
            write_entry(&mut zip, "word/_rels/document.xml.rels", br#"<Relationships>
                <Relationship Id="one" Type="drawing/image" Target="media/one/same.png"/>
                <Relationship Id="two" Type="drawing/image" Target="media/two/same.png"/>
                <Relationship Id="external" Type="drawing/image" TargetMode="External" Target="media/one/same.png"/>
                <Relationship Id="unreferenced" Type="drawing/image" Target="media/two/same.png"/>
                <Relationship Id="linked" Type="drawing/image" Target="media/two/same.png"/>
                <Relationship Id="wrong-type" Type="drawing/image" Target="document.xml"/>
            </Relationships>"#);
            write_entry(&mut zip, "word/media/one/same.png", first);
            write_entry(&mut zip, "word/media/two/same.png", second);
            zip.finish().unwrap();
        }
        let dir = tempdir().unwrap();
        let workspace = dir.path().join("workspace");
        fs::create_dir(&workspace).unwrap();
        let path = workspace.join("notes.docx");
        let db = Database::open_memory().unwrap();
        let source = db
            .add_source(CreateSourceInput {
                root_path: workspace.to_str().unwrap().into(),
                include_globs: vec![],
                exclude_globs: vec![],
                watch_enabled: false,
            })
            .unwrap();
        let cache = dir.path().join("assets");
        let options = PreviewBuildOptions {
            inline_embedded_images: true,
            asset_cache_dir: Some(cache.clone()),
            ..Default::default()
        };
        let red = png([255, 0, 0]);
        let blue = png([0, 0, 255]);
        // Each new preview must use its own ZIP even if the filename, image
        // basenames and relationship IDs all match the previous document.
        for (one, two) in [(&red, &blue), (&blue, &red)] {
            document(&path, one, two);
            let (file, _) = open_paired_file(&db, path.to_str().unwrap()).unwrap();
            let StructuredPreview::Document { assets, .. } =
                preview_docx(file, "unused", &options).unwrap()
            else {
                panic!("expected document");
            };
            assert_eq!(assets.len(), 2);
            for (asset, id, bytes) in [(&assets[0], "one", one), (&assets[1], "two", two)] {
                assert_eq!(asset.id, id);
                let payload = asset.path.strip_prefix("data:image/png;base64,").unwrap();
                assert_eq!(STANDARD.decode(payload).unwrap(), *bytes);
                assert!(open_paired_file(&db, &asset.path).is_err());
            }
            assert!(!cache.exists());
        }
        let mut oversized = red;
        oversized.resize(8 * 1024 * 1024 + 1, 0);
        document(&path, &oversized, &blue);
        let (file, _) = open_paired_file(&db, path.to_str().unwrap()).unwrap();
        let StructuredPreview::Document { assets, blocks } =
            preview_docx(file, "unused", &options).unwrap()
        else {
            panic!("expected document");
        };
        assert_eq!(assets.len(), 1);
        assert_eq!(assets[0].id, "two");
        assert!(blocks.iter().any(
            |block| matches!(block, PreviewBlock::Image { asset_id, .. } if asset_id == "one")
        ));
        db.delete_source(&source.id).unwrap();
        assert!(open_paired_file(&db, path.to_str().unwrap()).is_err());
    }

    #[test]
    fn preview_preserves_native_positions_before_omitting_empty_blocks() {
        let mut document = parse_xml(r#"<w:document xmlns:w="word"><w:body>
          <w:p/><w:p><w:r><w:t>Approved</w:t></w:r></w:p><w:p><w:r><w:t>Approved</w:t></w:r></w:p>
          <w:tbl/><w:tbl><w:tr/><w:tr><w:tc><w:p><w:r><w:t>Value</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
          </w:body></w:document>"#).unwrap();
        assign_source_indices(&mut document, &mut 0, &mut 0, &mut 0);
        let body = document.child("document").unwrap().child("body").unwrap();
        let blocks = parse_blocks(body, &DocxContext::default());
        let json = serde_json::to_value(&blocks).unwrap();
        assert_eq!(json[0]["sourceParagraph"], 2);
        assert_eq!(json[1]["sourceParagraph"], 3);
        assert_eq!(json[3]["sourceTable"], 2);
        assert_eq!(json[3]["rows"][1]["sourceRow"], 2);
        assert_eq!(
            json[3]["rows"][1]["cells"][0]["blocks"][0]["sourceParagraph"],
            4
        );
        let image = serde_json::to_value(PreviewBlock::Image {
            asset_id: "image-1".into(),
            alt: None,
            width: None,
            alignment: None,
            source_paragraph: None,
        })
        .unwrap();
        assert_eq!(image["assetId"], "image-1");
    }

    #[test]
    fn docx_content_controls_preserve_grid_merges_and_run_boundaries() {
        let mut root = parse_xml(
            r#"<w:body xmlns:w="urn:word">
          <w:sdt><w:sdtContent><w:tbl>
            <w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/><w:vMerge w:val="restart"/></w:tcPr>
              <w:p><w:ins><w:r><w:t>A &amp; B &#x2022; C</w:t></w:r></w:ins></w:p></w:tc></w:tr>
            <w:tr><w:tc><w:tcPr><w:gridSpan w:val="2"/><w:vMerge/></w:tcPr><w:p/></w:tc>
              <w:tc><w:p><w:r><w:t>kept</w:t></w:r></w:p></w:tc></w:tr>
          </w:tbl></w:sdtContent></w:sdt>
          <w:p><w:r><w:rPr><w:b w:val="0"/><w:sz w:val="23"/></w:rPr>
            <w:t>before</w:t><w:br w:type="page"/><w:t>after</w:t></w:r></w:p>
        </w:body>"#,
        )
        .unwrap();
        assign_source_indices(&mut root, &mut 0, &mut 0, &mut 0);
        let blocks = parse_blocks(root.child("body").unwrap(), &DocxContext::default());
        let json = serde_json::to_value(blocks).unwrap();
        let cell = &json[0]["rows"][0]["cells"][0];
        assert_eq!(cell["rowSpan"], 2);
        assert_eq!(cell["colSpan"], 2);
        assert_eq!(cell["blocks"][0]["runs"][0]["text"], "A & B • C");
        assert_eq!(
            json[0]["rows"][1]["cells"][0]["blocks"][0]["sourceParagraph"],
            3
        );
        assert_eq!(json[1]["runs"][0]["text"], "before");
        assert_eq!(json[2]["type"], "pageBreak");
        assert_eq!(json[3]["runs"][0]["text"], "after");
        assert_eq!(json[3]["runs"][0]["bold"], false);
        assert_eq!(json[3]["runs"][0]["fontPoints"], 11.5);
        assert_eq!(json[3]["sourceParagraph"], 4);
    }

    #[test]
    fn preview_docx_extracts_structured_blocks_and_assets() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("sample.docx");
        write_docx(&path);
        let options = PreviewBuildOptions {
            asset_cache_dir: Some(dir.path().join("assets")),
            ..Default::default()
        };

        let preview = preview_docx(fs::File::open(&path).unwrap(), "hash", &options).unwrap();

        let StructuredPreview::Document { blocks, assets } = preview else {
            panic!("expected document preview");
        };
        assert!(matches!(blocks[0], PreviewBlock::Heading { level: 1, .. }));
        assert!(blocks
            .iter()
            .any(|block| matches!(block, PreviewBlock::List { ordered: true, .. })));
        assert!(blocks
            .iter()
            .any(|block| matches!(block, PreviewBlock::Table { rows, .. } if rows.len() == 1)));
        assert!(blocks.iter().any(
            |block| matches!(block, PreviewBlock::Image { asset_id, .. } if asset_id == "rIdImage")
        ));
        assert!(blocks
            .iter()
            .any(|block| matches!(block, PreviewBlock::PageBreak)));
        assert_eq!(assets.len(), 1);
        assert!(Path::new(&assets[0].path).exists());
    }
}
