//! Bound a PresentationML preview to the authorized package. A slide keeps
//! selectable source text and notes even when a drawing cannot be reproduced.
use super::{
    model::{PreviewAsset, PreviewBlock, StructuredPreview},
    xml::{parse_xml, XmlNode as Node},
    PreviewBuildOptions,
};
use crate::document_structure::{presentation_slides, slide_text};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Serialize;
use std::{
    collections::HashMap,
    io::{Read, Seek},
};
use zip::ZipArchive;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlideLayout {
    width: f64,
    height: f64,
    background: String,
    shapes: Vec<Shape>,
    partial: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Shape {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    insets: Option<[f64; 4]>,
    bounds: [f64; 4],
    rotation: f64,
    geometry: String,
    fill: Option<String>,
    stroke: Option<String>,
    weight: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    alt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    anchor: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    paragraphs: Vec<Paragraph>,
    #[serde(skip_serializing_if = "Option::is_none")]
    table: Option<Table>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chart: Option<Chart>,
}

#[derive(Debug, Clone, Serialize)]
struct Paragraph {
    align: String,
    runs: Vec<Run>,
}
#[derive(Debug, Clone, Serialize)]
struct Run {
    text: String,
    size: f64,
    color: String,
    bold: bool,
    italic: bool,
    underline: bool,
    family: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct Table {
    columns: Vec<f64>,
    rows: Vec<Vec<Cell>>,
    heights: Vec<f64>,
    header: bool,
    striped: bool,
    accent: String,
}
#[derive(Debug, Clone, Serialize)]
struct Cell {
    text: String,
    width: u16,
    height: u16,
    fill: Option<String>,
    color: Option<String>,
}

fn flag(node: &Node, name: &str) -> bool {
    matches!(node.attr(name), Some("true" | "1" | "on"))
}

fn table_data(grid: &Node, theme: &Theme) -> Table {
    let props = grid.child("tblPr");
    let columns = grid
        .child("tblGrid")
        .into_iter()
        .flat_map(|v| v.children_named("gridCol"))
        .map(|c| points(c, "w"))
        .collect();
    let mut rows = Vec::new();
    let mut heights = Vec::new();
    for row in grid.children_named("tr") {
        heights.push(points(row, "h"));
        rows.push(
            row.children_named("tc")
                .filter(|c| !flag(c, "hMerge") && !flag(c, "vMerge"))
                .map(|c| {
                    let body = c.child("txBody");
                    let span = |key| {
                        c.attr(key)
                            .and_then(|n| n.parse::<u16>().ok())
                            .unwrap_or(1)
                            .clamp(1, 1000)
                    };
                    Cell {
                        text: body
                            .map(|b| {
                                b.children_named("p")
                                    .map(Node::text_content)
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            })
                            .unwrap_or_default(),
                        width: span("gridSpan"),
                        height: span("rowSpan"),
                        fill: c.child("tcPr").and_then(|p| solid(p, theme)),
                        color: body
                            .and_then(|b| descendant(b, "rPr"))
                            .and_then(|p| solid(p, theme)),
                    }
                })
                .collect(),
        );
    }
    Table {
        columns,
        rows,
        heights,
        header: props.is_some_and(|p| flag(p, "firstRow")),
        striped: props.is_some_and(|p| flag(p, "bandRow")),
        accent: theme
            .get("accent1")
            .cloned()
            .unwrap_or_else(|| "#4f81bd".into()),
    }
}

#[derive(Debug, Clone, Serialize)]
struct Chart {
    title: String,
    legend: bool,
    labels: bool,
    grid: bool,
    gap: f64,
    kind: String,
    categories: Vec<String>,
    series: Vec<Series>,
}
#[derive(Debug, Clone, Serialize)]
struct Series {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    categories: Option<Vec<String>>,
    values: Vec<Option<f64>>,
    color: String,
}

const EMU: f64 = 12_700.0;
const XML_BUDGET: usize = 48 * 1024 * 1024;
const MEDIA_BUDGET: usize = 8 * 1024 * 1024;
const PART_LIMIT: usize = 8 * 1024 * 1024;
const MAX_SHAPES: usize = 4096;

fn number(node: &Node, attr: &str, default: f64) -> f64 {
    node.attr(attr)
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}
fn points(node: &Node, attr: &str) -> f64 {
    (number(node, attr, 0.) / EMU).clamp(-100_000., 100_000.)
}
fn descendant<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    if node.name == name {
        return Some(node);
    }
    node.children
        .iter()
        .find_map(|child| descendant(child, name))
}

fn read_part<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    name: &str,
    budget: &mut usize,
) -> Option<Vec<u8>> {
    let entry = zip.by_name(name).ok()?;
    let limit = PART_LIMIT.min(*budget);
    if entry.size() == 0 || entry.size() > limit as u64 {
        return None;
    }
    let mut bytes = Vec::new();
    let result = entry.take(limit as u64 + 1).read_to_end(&mut bytes);
    *budget = budget.saturating_sub(bytes.len());
    result.ok()?;
    (bytes.len() <= limit).then_some(bytes)
}

fn xml<R: Read + Seek>(zip: &mut ZipArchive<R>, name: &str, budget: &mut usize) -> Option<Node> {
    let bytes = read_part(zip, name, budget)?;
    parse_xml(std::str::from_utf8(&bytes).ok()?)
        .ok()?
        .children
        .into_iter()
        .next()
}

// Resolve archive names only. Links, data URLs, file URLs and paths outside
// the presentation are never opened, even if a relationship is mislabeled.
fn internal_part(source: &str, target: &str) -> Option<String> {
    if target.contains(['\\', ':', '?', '#', '\0']) || target.starts_with("//") {
        return None;
    }
    let mut path = if target.starts_with('/') {
        Vec::new()
    } else {
        source.rsplit_once('/')?.0.split('/').collect()
    };
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                path.pop()?;
            }
            _ => path.push(segment),
        }
    }
    (path.first().copied() == Some("ppt")).then(|| path.join("/"))
}

type Links = HashMap<String, String>;
fn links<R: Read + Seek>(zip: &mut ZipArchive<R>, source: &str, budget: &mut usize) -> Links {
    let Some((base, file)) = source.rsplit_once('/') else {
        return Links::new();
    };
    let Some(root) = xml(zip, &format!("{base}/_rels/{file}.rels"), budget) else {
        return Links::new();
    };
    root.children_named("Relationship")
        .filter_map(|rel| {
            if rel
                .attr("TargetMode")
                .is_some_and(|v| !v.eq_ignore_ascii_case("Internal"))
            {
                return None;
            }
            let path = internal_part(source, rel.attr("Target")?)?;
            Some((rel.attr("Id")?.to_string(), path))
        })
        .collect()
}

type Theme = HashMap<String, String>;
fn rgb(value: &str) -> Option<String> {
    (value.len() == 6 && value.bytes().all(|b| b.is_ascii_hexdigit())).then(|| format!("#{value}"))
}
fn theme_colors(root: Option<Node>) -> Theme {
    let mut colors = Theme::new();
    if let Some(scheme) = root.as_ref().and_then(|n| descendant(n, "clrScheme")) {
        for item in &scheme.children {
            let Some(source) = item.children.first() else {
                continue;
            };
            if let Some(color) = source
                .attr("lastClr")
                .or_else(|| source.attr("val"))
                .and_then(rgb)
            {
                colors.insert(item.name.clone(), color);
            }
        }
    }
    colors
}
fn color(node: &Node, theme: &Theme) -> Option<String> {
    if let Some(hex) = node
        .child("srgbClr")
        .and_then(|n| n.attr("val"))
        .and_then(rgb)
    {
        return Some(hex);
    }
    let key = node.child("schemeClr")?.attr("val")?;
    theme
        .get(match key {
            "tx1" => "dk1",
            "tx2" => "dk2",
            "bg1" => "lt1",
            "bg2" => "lt2",
            other => other,
        })
        .cloned()
}
fn solid(node: &Node, theme: &Theme) -> Option<String> {
    color(node.child("solidFill")?, theme)
}

fn paragraphs(body: &Node, theme: &Theme, title: bool) -> Vec<Paragraph> {
    body.children_named("p")
        .map(|p| {
            let props = p.child("pPr");
            let defaults = props.and_then(|n| n.child("defRPr"));
            let mut runs = Vec::new();
            for run in &p.children {
                let text = match run.name.as_str() {
                    "br" => "\n".to_string(),
                    "r" | "fld" => run.child("t").map(Node::text_content).unwrap_or_default(),
                    _ => continue,
                };
                if text.is_empty() {
                    continue;
                }
                let style = run.child("rPr");
                let attr = |key: &str| {
                    style
                        .and_then(|r| r.attr(key))
                        .or_else(|| defaults.and_then(|r| r.attr(key)))
                };
                let size = attr("sz")
                    .and_then(|v| v.parse::<u32>().ok())
                    .map(|v| f64::from(v) / 100.)
                    .unwrap_or(if title { 32. } else { 18. })
                    .clamp(2., 400.);
                let color = style
                    .and_then(|r| solid(r, theme))
                    .or_else(|| defaults.and_then(|r| solid(r, theme)))
                    .unwrap_or_else(|| {
                        theme
                            .get("dk1")
                            .cloned()
                            .unwrap_or_else(|| "#172134".into())
                    });
                let family = style
                    .and_then(|r| r.child(if text.is_ascii() { "latin" } else { "ea" }))
                    .and_then(|n| n.attr("typeface"))
                    .filter(|s| {
                        !s.starts_with('+')
                            && s.len() <= 100
                            && s.chars()
                                .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
                    })
                    .map(String::from);
                runs.push(Run {
                    text,
                    size,
                    color,
                    bold: matches!(attr("b"), Some("1" | "true")),
                    italic: matches!(attr("i"), Some("1" | "true")),
                    underline: attr("u").is_some_and(|v| v != "none"),
                    family,
                });
            }
            if let (Some(first), Some(bullet)) = (
                runs.first_mut(),
                props
                    .and_then(|n| n.child("buChar"))
                    .and_then(|n| n.attr("char")),
            ) {
                if let Some(c) = bullet.chars().next() {
                    first.text.insert_str(0, &format!("{c} "));
                }
            }
            Paragraph {
                align: props.and_then(|n| n.attr("algn")).unwrap_or("l").to_owned(),
                runs,
            }
        })
        .collect()
}

fn chart_data(node: &Node, theme: &Theme, partial: &mut bool) -> Option<Chart> {
    let area = descendant(node, "plotArea")?;
    let graphs = area
        .children
        .iter()
        .filter(|g| g.name.ends_with("Chart"))
        .collect::<Vec<_>>();
    let graph = *graphs.first()?;
    let mut table_only = graphs.len() > 1
        || !matches!(
            graph.name.as_str(),
            "barChart" | "lineChart" | "pieChart" | "doughnutChart"
        )
        || graph.child("barDir").and_then(|n| n.attr("val")) == Some("bar")
        || matches!(
            graph.child("grouping").and_then(|n| n.attr("val")),
            Some("stacked" | "percentStacked")
        );
    let mut clipped = false;
    let mut categories = Vec::new();
    let mut series = Vec::new();
    // Preserve source indexes. Empty values never become zeroes or shift
    // later points to an earlier category.
    let mut points = |s: &Node, kind: &str| -> Vec<String> {
        let mut values = Vec::new();
        if let Some(parent) = s.child(kind).and_then(|n| {
            descendant(n, "strCache")
                .or_else(|| descendant(n, "numCache"))
                .or_else(|| n.child("numLit"))
                .or_else(|| n.child("strLit"))
        }) {
            for point in parent.children_named("pt") {
                let Some(index) = point
                    .attr("idx")
                    .and_then(|i| i.parse::<usize>().ok())
                    .filter(|i| *i < 1024)
                else {
                    clipped = true;
                    continue;
                };
                values.resize(values.len().max(index + 1), String::new());
                values[index] = point.child("v").map(Node::text_content).unwrap_or_default();
            }
        }
        values
    };
    for (index, s) in graphs
        .iter()
        .flat_map(|g| g.children_named("ser"))
        .enumerate()
    {
        if index >= 32 {
            *partial = true;
            break;
        }
        let labels = points(
            s,
            if s.child("cat").is_some() {
                "cat"
            } else {
                "xVal"
            },
        );
        let own_labels = if categories.is_empty() {
            categories = labels;
            None
        } else if !labels.is_empty() && labels != categories {
            table_only = true;
            Some(labels)
        } else {
            None
        };
        let values = points(
            s,
            if s.child("val").is_some() {
                "val"
            } else {
                "yVal"
            },
        )
        .iter()
        .map(|x| x.parse::<f64>().ok().filter(|v| v.is_finite()))
        .collect::<Vec<_>>();
        if values.is_empty() {
            *partial = true;
            continue;
        }
        let name = s
            .child("tx")
            .and_then(|n| descendant(n, "v"))
            .map(Node::text_content)
            .unwrap_or_default();
        let color = s
            .child("spPr")
            .and_then(|p| solid(p, theme))
            .or_else(|| theme.get(&format!("accent{}", index % 6 + 1)).cloned())
            .unwrap_or_else(|| "#3568bb".into());
        series.push(Series {
            name,
            categories: own_labels,
            values,
            color,
        });
    }
    if matches!(graph.name.as_str(), "pieChart" | "doughnutChart")
        && (series.len() != 1
            || series
                .iter()
                .any(|s| s.values.iter().flatten().any(|v| *v < 0.)))
    {
        table_only = true;
    }
    *partial |= clipped || table_only;
    let title = descendant(node, "title")
        .and_then(|n| descendant(n, "t"))
        .map(Node::text_content)
        .unwrap_or_default();
    let legend = descendant(node, "legend").is_some();
    let auto = descendant(node, "autoTitleDeleted").is_some_and(|n| !flag(n, "val"));
    let title = if title.is_empty() && auto && series.len() == 1 {
        series[0].name.clone()
    } else {
        title
    };
    (!series.is_empty()).then(|| Chart {
        title,
        legend,
        labels: descendant(graph, "showVal").is_some_and(|n| flag(n, "val")),
        grid: descendant(area, "majorGridlines").is_some(),
        gap: graph
            .child("gapWidth")
            .map(|p| number(p, "val", 150.))
            .unwrap_or(150.)
            .clamp(0., 500.)
            / 100.,
        kind: if table_only {
            "data".into()
        } else {
            graph.name.clone()
        },
        categories,
        series,
    })
}

#[derive(Clone, Copy)]
struct Transform {
    x: f64,
    y: f64,
    sx: f64,
    sy: f64,
}
impl Transform {
    fn group(self, t: &Node) -> Option<Self> {
        let child = t.child("chExt")?;
        let origin = t.child("chOff")?;
        let [x, y, w, h] = self.bounds(t)?;
        let (cw, ch) = (points(child, "cx"), points(child, "cy"));
        if cw <= 0. || ch <= 0. {
            return None;
        }
        let (sx, sy) = (w / cw, h / ch);
        Some(Self {
            x: x - sx * points(origin, "x"),
            y: y - sy * points(origin, "y"),
            sx,
            sy,
        })
    }
    fn bounds(self, t: &Node) -> Option<[f64; 4]> {
        let off = t.child("off")?;
        let ext = t.child("ext")?;
        let bounds = [
            self.x + points(off, "x") * self.sx,
            self.y + points(off, "y") * self.sy,
            (points(ext, "cx") * self.sx).max(0.5),
            (points(ext, "cy") * self.sy).max(0.5),
        ];
        bounds
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 100_000.)
            .then_some(bounds)
    }
}
const ROOT: Transform = Transform {
    x: 0.,
    y: 0.,
    sx: 1.,
    sy: 1.,
};

fn placeholder(node: &Node) -> Option<&Node> {
    node.children
        .iter()
        .find(|child| child.name.starts_with("nv"))?
        .child("nvPr")?
        .child("ph")
}
fn transform(node: &Node) -> Option<&Node> {
    node.child("xfrm")
        .or_else(|| node.child("spPr")?.child("xfrm"))
}
fn placeholder_bounds(slide: &Node) -> HashMap<String, [f64; 4]> {
    let mut result = HashMap::new();
    if let Some(tree) = descendant(slide, "spTree") {
        for shape in &tree.children {
            if let Some((ph, bounds)) =
                placeholder(shape).zip(transform(shape).and_then(|t| ROOT.bounds(t)))
            {
                result.insert(ph.attr("idx").unwrap_or("0").to_string(), bounds);
            }
        }
    }
    result
}

#[derive(Default)]
struct Placeholders {
    background: Option<String>,
    positions: HashMap<String, [f64; 4]>,
}

struct Deck<R: Read + Seek> {
    zip: ZipArchive<R>,
    theme: Theme,
    width: f64,
    height: f64,
    media_remaining: usize,
    xml_remaining: usize,
    shapes_remaining: usize,
    assets: HashMap<String, PreviewAsset>,
    layouts: HashMap<String, std::sync::Arc<Placeholders>>,
}

impl<R: Read + Seek> Deck<R> {
    fn image(&mut self, path: &str) -> Option<String> {
        if !path.starts_with("ppt/media/") {
            return None;
        }
        if let Some(asset) = self.assets.get(path) {
            return Some(asset.id.clone());
        }
        let bytes = read_part(&mut self.zip, path, &mut self.media_remaining)?;
        let mime = crate::managed_assets::detect_image_media_type(&bytes)?;
        let (width, height) = image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()
            .ok()?
            .into_dimensions()
            .ok()?;
        if width == 0 || height == 0 || u64::from(width) * u64::from(height) > 48_000_000 {
            return None;
        }
        let id = format!("slide-image-{}", self.assets.len());
        self.assets.insert(
            path.into(),
            PreviewAsset {
                id: id.clone(),
                kind: "image".into(),
                mime_type: mime.into(),
                width: Some(width),
                height: Some(height),
                path: format!("data:{mime};base64,{}", STANDARD.encode(bytes)),
            },
        );
        Some(id)
    }

    fn template(&mut self, links: &Links) -> std::sync::Arc<Placeholders> {
        let Some(path) = links.values().find(|s| s.starts_with("ppt/slideLayouts/")) else {
            return Default::default();
        };
        self.layouts
            .entry(path.to_owned())
            .or_insert_with(|| {
                let data = xml(&mut self.zip, path, &mut self.xml_remaining);
                let mut positions = data.as_ref().map(placeholder_bounds).unwrap_or_default();
                let mut background = data
                    .as_ref()
                    .and_then(|n| descendant(n, "bgPr"))
                    .and_then(|n| solid(n, &self.theme));
                if let Some(master) = self::links(&mut self.zip, path, &mut self.xml_remaining)
                    .values()
                    .find(|s| s.starts_with("ppt/slideMasters/"))
                    .and_then(|p| xml(&mut self.zip, p, &mut self.xml_remaining))
                {
                    for (key, value) in placeholder_bounds(&master) {
                        positions.entry(key).or_insert(value);
                    }
                    background = background.or_else(|| {
                        descendant(&master, "bgPr").and_then(|n| solid(n, &self.theme))
                    });
                }
                std::sync::Arc::new(Placeholders {
                    positions,
                    background,
                })
            })
            .clone()
    }

    fn draw(
        &mut self,
        parent: &Node,
        space: Transform,
        rels: &Links,
        placeholders: &Placeholders,
        layout: &mut SlideLayout,
    ) {
        for node in &parent.children {
            if self.shapes_remaining == 0 {
                layout.partial = true;
                return;
            }
            match node.name.as_str() {
                "grpSp" => {
                    let group = node
                        .child("grpSpPr")
                        .and_then(|p| p.child("xfrm"))
                        .and_then(|xf| space.group(xf));
                    self.draw(node, group.unwrap_or(space), rels, placeholders, layout);
                    continue;
                }
                "AlternateContent" => {
                    if let Some(branch) = node.child("Fallback").or_else(|| node.child("Choice")) {
                        self.draw(branch, space, rels, placeholders, layout);
                    }
                    continue;
                }
                "sp" | "pic" | "cxnSp" | "graphicFrame" => {}
                _ => continue,
            }
            let ph = placeholder(node);
            let geometry = transform(node);
            let Some(bounds) = geometry.and_then(|t| space.bounds(t)).or_else(|| {
                placeholders
                    .positions
                    .get(ph?.attr("idx").unwrap_or("0"))
                    .copied()
            }) else {
                layout.partial = true;
                continue;
            };
            self.shapes_remaining -= 1;
            let props = node.child("spPr");
            let line = props.and_then(|p| p.child("ln"));
            let mut shape = Shape {
                id: descendant(node, "cNvPr")
                    .and_then(|n| n.attr("id"))
                    .and_then(|s| s.parse().ok()),
                bounds,
                geometry: props
                    .and_then(|p| p.child("prstGeom"))
                    .and_then(|n| n.attr("prst"))
                    .unwrap_or(if node.name == "cxnSp" { "line" } else { "rect" })
                    .to_string(),
                rotation: geometry
                    .map(|n| number(n, "rot", 0.) / 60000. % 360.)
                    .unwrap_or(0.),
                fill: props.and_then(|p| solid(p, &self.theme)),
                stroke: line.and_then(|n| solid(n, &self.theme)),
                weight: line.map(|n| points(n, "w")).unwrap_or(1.).clamp(0.5, 20.),
                alt: descendant(node, "cNvPr")
                    .and_then(|n| n.attr("descr"))
                    .map(String::from),
                ..Default::default()
            };
            if let Some(body) = node.child("txBody") {
                let title = matches!(ph.and_then(|p| p.attr("type")), Some("title" | "ctrTitle"));
                shape.paragraphs = paragraphs(body, &self.theme, title);
                if let Some(p) = body.child("bodyPr") {
                    shape.anchor = p.attr("anchor").map(String::from);
                    let inset =
                        |key, default| (number(p, key, default * EMU) / EMU).clamp(0., 1000.);
                    shape.insets = Some([
                        inset("tIns", 3.6),
                        inset("rIns", 7.2),
                        inset("bIns", 3.6),
                        inset("lIns", 7.2),
                    ]);
                }
            }
            if let Some(blip) = descendant(node, "blip") {
                shape.image = blip
                    .attr("embed")
                    .and_then(|id| rels.get(id))
                    .and_then(|path| self.image(path));
                layout.partial |= shape.image.is_none();
            }
            if let Some(table) = descendant(node, "tbl") {
                shape.table = Some(table_data(table, &self.theme));
            } else if let Some(chart) = descendant(node, "chart") {
                shape.chart = chart
                    .attr("id")
                    .and_then(|id| rels.get(id))
                    .filter(|p| p.starts_with("ppt/charts/"))
                    .and_then(|path| xml(&mut self.zip, path, &mut self.xml_remaining))
                    .and_then(|root| chart_data(&root, &self.theme, &mut layout.partial));
                layout.partial |= shape.chart.is_none();
            } else if node.name == "graphicFrame" {
                layout.partial = true;
            }
            layout.shapes.push(shape);
        }
    }

    fn layout(&mut self, root: &Node, rels: &Links) -> Option<Box<SlideLayout>> {
        let tree = descendant(root, "spTree")?;
        let template = self.template(rels);
        let background = descendant(root, "bgPr")
            .and_then(|n| solid(n, &self.theme))
            .or_else(|| template.background.clone())
            .unwrap_or_else(|| "#ffffff".into());
        let mut layout = SlideLayout {
            width: self.width,
            height: self.height,
            background,
            shapes: Vec::new(),
            partial: false,
        };
        if let Some(blip) = descendant(root, "bg").and_then(|n| descendant(n, "blip")) {
            let image = blip
                .attr("embed")
                .and_then(|id| rels.get(id))
                .and_then(|path| self.image(path));
            layout.partial |= image.is_none();
            layout.shapes.push(Shape {
                bounds: [0., 0., self.width, self.height],
                image,
                ..Default::default()
            });
        }
        self.draw(tree, ROOT, rels, &template, &mut layout);
        (!layout.shapes.is_empty()).then(|| Box::new(layout))
    }
}

fn append_text(dest: &mut String, value: &str, remaining: &mut usize) -> bool {
    let value = value.trim();
    let end = value.floor_char_boundary(value.len().min(*remaining));
    if end > 0 {
        if !dest.is_empty() {
            dest.push('\n');
        }
        dest.push_str(&value[..end]);
    }
    *remaining -= end;
    end < value.len()
}

/// The overview batches slides. Opening a specific number gets its own text,
/// media and layout budgets, even at the end of a very long presentation.
pub(super) fn preview_pptx(
    reader: impl Read + Seek,
    options: &PreviewBuildOptions,
) -> Result<StructuredPreview, String> {
    let mut zip = ZipArchive::new(reader).map_err(|e| e.to_string())?;
    let slides = presentation_slides(&mut zip).map_err(|e| e.to_string())?;
    let mut xml_remaining = XML_BUDGET;
    let (width, height) = xml(&mut zip, "ppt/presentation.xml", &mut xml_remaining)
        .and_then(|p| p.child("sldSz").map(|s| (points(s, "cx"), points(s, "cy"))))
        .filter(|(w, h)| *w >= 1. && *h >= 1. && (0.15..=7.).contains(&(w / h)))
        .unwrap_or((960., 540.));
    let theme = theme_colors(xml(&mut zip, "ppt/theme/theme1.xml", &mut xml_remaining));
    let mut deck = Deck {
        zip,
        width,
        height,
        theme,
        xml_remaining,
        media_remaining: MEDIA_BUDGET,
        shapes_remaining: MAX_SHAPES,
        assets: HashMap::new(),
        layouts: HashMap::new(),
    };
    let mut blocks = Vec::new();
    let start = options.focus_slide.unwrap_or(1).saturating_sub(1) as usize;
    let count = if options.focus_slide.is_some() { 1 } else { 80 };
    let mut remaining = 512 * 1024;
    let mut truncated = false;
    for (index, part) in slides.iter().enumerate().skip(start).take(count) {
        let Some(bytes) = read_part(&mut deck.zip, part, &mut deck.xml_remaining) else {
            if blocks.is_empty() {
                return Err(format!(
                    "Slide {} is missing or too large for inline preview.",
                    index + 1
                ));
            }
            truncated = true;
            break;
        };
        let xml = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
        let mut text = String::new();
        let mut notes = String::new();
        truncated |= append_text(
            &mut text,
            &slide_text(xml).map_err(|e| e.to_string())?,
            &mut remaining,
        );
        let rels = links(&mut deck.zip, part, &mut deck.xml_remaining);
        for path in rels.values().filter(|s| s.starts_with("ppt/notesSlides/")) {
            if let Some(note) = read_part(&mut deck.zip, path, &mut deck.xml_remaining)
                .and_then(|v| String::from_utf8(v).ok())
                .and_then(|s| slide_text(&s).ok())
            {
                truncated |= append_text(&mut notes, &note, &mut remaining);
            }
        }
        let layout = parse_xml(xml)
            .ok()
            .and_then(|root| deck.layout(&root, &rels));
        if let Some(layout) = &layout {
            for chart in layout.shapes.iter().filter_map(|s| s.chart.as_ref()) {
                truncated |= append_text(&mut text, &chart.title, &mut remaining);
                truncated |= append_text(&mut text, &chart.categories.join(" · "), &mut remaining);
                for series in &chart.series {
                    if let Some(labels) = &series.categories {
                        truncated |= append_text(&mut text, &labels.join(" · "), &mut remaining);
                    }
                    let values = series
                        .values
                        .iter()
                        .map(|x| x.map(|n| n.to_string()).unwrap_or_else(|| "—".into()))
                        .collect::<Vec<_>>();
                    truncated |= append_text(
                        &mut text,
                        &format!("{}  {}", series.name, values.join(" · ")),
                        &mut remaining,
                    );
                }
            }
        }
        blocks.push(PreviewBlock::Slide {
            number: index as u32 + 1,
            slide_count: slides.len() as u32,
            text,
            notes,
            layout,
        });
        if remaining == 0 {
            truncated |= options.focus_slide.is_none() && index + 1 < slides.len();
            break;
        }
    }
    if truncated || (options.focus_slide.is_none() && slides.len() > count) {
        blocks.push(PreviewBlock::Unsupported {
            message: "The overview is partial. Open a slide by number to inspect it separately."
                .into(),
        });
    }
    let mut assets = deck.assets.into_values().collect::<Vec<_>>();
    assets.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(StructuredPreview::Document { blocks, assets })
}
