//! Declarative, display-local annotations. A transaction changes drawing state
//! only. There is no OS input, filesystem or capability handle in this model.
use super::computer_use_tool::GuideLabel;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::VecDeque;

type Point = [i32; 2];
type Failure = &'static str;
const MAX_EDITS: usize = 16;
const MAX_SHAPES: usize = 64;
const HISTORY: usize = 32;
const BAD: Failure =
    "Invalid annotation. Use public labels and 0..1000 points on the current display.";
const MISSING: Failure =
    "Unknown annotation or invalid port. Inspect the current display's drawing IDs.";
const BOUNDS: Failure = "The annotation crosses the available display or a protected region.";

pub(crate) fn instructions() -> &'static str {
    "Use action=annotate with one current frame and edits (1-16). Draw only, no pointer input. Coordinates are integer pairs [x,y] in 0..1000 of that frame. Each op=put needs a unique short ASCII id or replaces that id. rect/circle: two opposite corners, fill=true for an area highlight. label: one point and short public text (font_size 10-36). line: two points, arrow=true points to the second. polyline: 2-32 points. highlighter: two points for a translucent yellow stroke over text (width 4-32). For connected lines replace either or both endpoints with source/target {id,port} on a shape (center/top/right/bottom/left). Points hold the unbound vertices only. Optional color #RRGGBB, ordinary width 1-8, arrow on lines, fill on boxes/ellipses. Other edits: move with id and absolute to:[x,y] for first point, copy with id,new_id,to, erase with id, clear, or undo/redo alone. Use one batch per related drawing. Example: [{\"op\":\"put\",\"id\":\"hint\",\"kind\":\"highlighter\",\"points\":[[100,220],[300,220]]}]."
}

pub(crate) fn schema() -> Value {
    let id = json!({"type":"string","pattern":"^[A-Za-z][A-Za-z0-9_-]{0,31}$"});
    let port = json!({"type":"object","properties":{"id":id,"port":{"type":"string","enum":["left","right","top","bottom","center"]}},"required":["id","port"],"additionalProperties":false});
    let point = json!({"type":"array","items":{"type":"integer","minimum":0,"maximum":1000},"minItems":2,"maxItems":2});
    json!({"type":"array","minItems":1,"maxItems":MAX_EDITS,"items":{
        "type":"object","additionalProperties":false,"required":["op"],
        "properties":{
            "op":{"type":"string","enum":["put","move","copy","erase","clear","undo","redo"]},
            "id":id,"new_id":id,"to":point,
            "kind":{"type":"string","enum":["rect","circle","label","line","polyline","highlighter"]},
            "text":{"type":"string","minLength":1,"maxLength":40},
            "points":{"type":"array","maxItems":32,"items":point},
            "source":port, "target":port,
            "color":{"type":"string","pattern":"^#[0-9A-Fa-f]{6}$"},
            "width":{"type":"integer","minimum":1,"maximum":32,"description":"1-8, or 4-32 for a translucent highlighter stroke."},
            "font_size":{"type":"integer","minimum":10,"maximum":36},
            "fill":{"type":"boolean"},"arrow":{"type":"boolean"}
        }
    }})
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    id: String,
    port: Port,
}
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Port {
    Left,
    Right,
    Top,
    Bottom,
    Center,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shape {
    pub id: String,
    pub kind: String,
    pub points: Vec<Point>,
    pub color: [u8; 3],
    pub width: u8,
    pub fill: bool,
    pub arrow: bool,
    pub text: Option<String>,
    pub font_size: u8,
    source: Option<Binding>,
    target: Option<Binding>,
}
impl Shape {
    /// The native font layout knows the actual caption bounds. End a
    /// connector at that edge so a label cannot cover its own arrowhead.
    pub(crate) fn snap_labels(&mut self, bounds: impl Fn(&str) -> Option<[i32; 4]>) {
        for (source, binding) in [(true, &self.source), (false, &self.target)] {
            let Some(binding) = binding else { continue };
            let Some([l, t, r, b]) = bounds(&binding.id) else {
                continue;
            };
            let center = [l.midpoint(r), t.midpoint(b)];
            if !source {
                self.points.reverse();
            }
            while self.points.len() > 2
                && (l..=r).contains(&self.points[1][0])
                && (t..=b).contains(&self.points[1][1])
            {
                self.points.remove(1);
            }
            let dx = self.points[1][0] - center[0];
            let dy = self.points[1][1] - center[1];
            let port = match binding.port {
                Port::Center
                    if i64::from(dx.abs()) * i64::from(b - t)
                        > i64::from(dy.abs()) * i64::from(r - l) =>
                {
                    if dx >= 0 {
                        Port::Right
                    } else {
                        Port::Left
                    }
                }
                Port::Center if dy >= 0 => Port::Bottom,
                Port::Center => Port::Top,
                port => port,
            };
            self.points[0] = match port {
                Port::Left => [l, center[1]],
                Port::Right => [r, center[1]],
                Port::Top => [center[0], t],
                Port::Bottom => [center[0], b],
                Port::Center => center,
            };
            if !source {
                self.points.reverse();
            }
        }
    }
    fn attached(&self) -> bool {
        self.source.is_some() || self.target.is_some()
    }
    fn anchors(&self, id: &str) -> bool {
        self.source
            .iter()
            .chain(self.target.iter())
            .any(|b| b.id == id)
    }
}
type Scene = Vec<Shape>;
#[derive(Clone, Default)]
pub(crate) struct Canvas {
    scene: Scene,
    undo: VecDeque<Scene>,
    redo: VecDeque<Scene>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Edit {
    Put {
        id: String,
        kind: String,
        #[serde(default)]
        points: Vec<Point>,
        color: Option<String>,
        width: Option<u8>,
        fill: Option<bool>,
        arrow: Option<bool>,
        text: Option<String>,
        font_size: Option<u8>,
        source: Option<Binding>,
        target: Option<Binding>,
    },
    Move {
        id: String,
        to: Point,
    },
    Copy {
        id: String,
        new_id: String,
        to: Point,
    },
    Erase {
        id: String,
    },
    Clear {},
    Undo {},
    Redo {},
}
fn id_ok(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id.as_bytes()[0].is_ascii_alphabetic()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
fn point_ok(p: Point) -> bool {
    p.into_iter().all(|n| (0..=1000).contains(&n))
}

fn rgb(value: &str) -> Option<[u8; 3]> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some([
        u8::from_str_radix(&hex[..2], 16).ok()?,
        u8::from_str_radix(&hex[2..4], 16).ok()?,
        u8::from_str_radix(&hex[4..], 16).ok()?,
    ])
}
fn parse(input: &Value) -> Result<Vec<Edit>, Failure> {
    let rows = input
        .as_array()
        .filter(|a| (1..=MAX_EDITS).contains(&a.len()))
        .ok_or(BAD)?;
    let mut parsed = Vec::new();
    for row in rows {
        let obj = row.as_object().ok_or(BAD)?;
        if obj.values().any(Value::is_null)
            || row["points"].as_array().is_some_and(|p| p.len() > 32)
        {
            return Err(BAD);
        }
        let edit: Edit = serde_json::from_value(row.clone()).map_err(|_| BAD)?;
        let ok = match &edit {
            Edit::Put {
                id,
                kind,
                points,
                color,
                width,
                fill,
                arrow,
                text,
                font_size,
                source,
                target,
            } => {
                let endpoints = source.iter().chain(target.iter());
                let count = points.len() + endpoints.clone().count();
                let line = matches!(kind.as_str(), "line" | "polyline");
                let geometry = match kind.as_str() {
                    "line" => count == 2,
                    "highlighter" => points.len() == 2,
                    "polyline" => (2..=32).contains(&count),
                    "rect" | "circle" => {
                        points.len() == 2
                            && points[0][0] != points[1][0]
                            && points[0][1] != points[1][1]
                    }
                    "label" => {
                        points.len() == 1
                            && text
                                .as_ref()
                                .is_some_and(|s| GuideLabel::try_from(s.clone()).is_ok())
                    }
                    _ => false,
                };
                id_ok(id)
                    && geometry
                    && points.iter().copied().all(point_ok)
                    && (line || (source.is_none() && target.is_none() && arrow.is_none()))
                    && (matches!(kind.as_str(), "rect" | "circle") || fill.is_none())
                    && (kind == "label" || (font_size.is_none() && text.is_none()))
                    && color.as_deref().is_none_or(|c| rgb(c).is_some())
                    && (if kind == "highlighter" { 4..=32 } else { 1..=8 })
                        .contains(&width.unwrap_or(if kind == "highlighter" { 16 } else { 3 }))
                    && (10..=36).contains(&font_size.unwrap_or(16))
                    && endpoints.into_iter().all(|b| id_ok(&b.id) && b.id != *id)
            }
            Edit::Move { id, to } => id_ok(id) && point_ok(*to),
            Edit::Copy { id, new_id, to } => {
                id_ok(id) && id_ok(new_id) && id != new_id && point_ok(*to)
            }
            Edit::Erase { id } => id_ok(id),
            Edit::Clear {} => true,
            Edit::Undo {} | Edit::Redo {} => rows.len() == 1,
        };
        if !ok {
            return Err(BAD);
        }
        parsed.push(edit)
    }
    Ok(parsed)
}
pub(crate) fn valid(edits: &Value) -> bool {
    parse(edits).is_ok()
}
pub(crate) fn labels(edits: &Value) -> Vec<&str> {
    edits
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|edit| edit["text"].as_str())
        .collect()
}
fn endpoint(scene: &Scene, b: &Binding) -> Result<Point, Failure> {
    let s = scene.iter().find(|o| o.id == b.id).ok_or(MISSING)?;
    if s.kind == "label" {
        return Ok(s.points[0]);
    }
    if !matches!(s.kind.as_str(), "rect" | "circle") {
        return Err(MISSING);
    }
    let [x, y] = s.points[0];
    let [right, bottom] = s.points[1];
    let mid = [x.midpoint(right), y.midpoint(bottom)];
    Ok(match b.port {
        Port::Center => mid,
        Port::Left => [x, mid[1]],
        Port::Right => [right, mid[1]],
        Port::Top => [mid[0], y],
        Port::Bottom => [mid[0], bottom],
    })
}
fn resolve(scene: &Scene) -> Result<Vec<Shape>, Failure> {
    scene
        .iter()
        .map(|o| {
            let mut shape = o.clone();
            if let Some(source) = &o.source {
                shape.points.insert(0, endpoint(scene, source)?)
            }
            if let Some(target) = &o.target {
                shape.points.push(endpoint(scene, target)?)
            }
            if shape.points.windows(2).any(|pair| pair[0] == pair[1]) {
                return Err(BAD);
            }
            Ok(shape)
        })
        .collect()
}

impl Canvas {
    pub(crate) fn shapes(&self) -> Vec<Shape> {
        // Only commit scenes with resolvable references.
        resolve(&self.scene).expect("committed canvas is valid")
    }

    pub(crate) fn apply(
        &mut self,
        edits: &Value,
        map: impl Fn(Point) -> Option<Point>,
    ) -> Result<(), Failure> {
        let edits = parse(edits)?;
        let mut scene = self.scene.clone();
        for edit in edits {
            match edit {
                Edit::Put {
                    id,
                    kind,
                    points,
                    color,
                    width,
                    fill,
                    arrow,
                    text,
                    font_size,
                    source,
                    target,
                } => {
                    let mut points = points
                        .into_iter()
                        .map(|p| map(p).ok_or(BOUNDS))
                        .collect::<Result<Vec<_>, _>>()?;
                    if matches!(kind.as_str(), "rect" | "circle") {
                        for i in 0..2 {
                            if points[0][i] == points[1][i] {
                                return Err(BAD);
                            }
                            if points[0][i] > points[1][i] {
                                let [a, b] = [points[0][i], points[1][i]];
                                points[0][i] = b;
                                points[1][i] = a;
                            }
                        }
                    }
                    let marker = kind == "highlighter";
                    let item = Shape {
                        id,
                        kind,
                        points,
                        color: color.as_deref().and_then(rgb).unwrap_or(if marker {
                            [0xff, 0xda, 0x24]
                        } else {
                            [0x14, 0xb8, 0xa6]
                        }),
                        width: width.unwrap_or(if marker { 16 } else { 3 }),
                        fill: fill.unwrap_or(false),
                        arrow: arrow.unwrap_or(false),
                        text: text.map(|t| t.trim().to_owned()),
                        font_size: font_size.unwrap_or(16),
                        source,
                        target,
                    };
                    if let Some(index) = scene.iter().position(|o| o.id == item.id) {
                        scene[index] = item;
                    } else {
                        scene.push(item)
                    }
                }
                Edit::Copy { id, new_id, to } => {
                    if scene.iter().any(|o| o.id == new_id) {
                        return Err(BAD);
                    }
                    let mut item = scene.iter().find(|o| o.id == id).ok_or(MISSING)?.clone();
                    item.id = new_id;
                    translate(&mut item, map(to).ok_or(BOUNDS)?)?;
                    scene.push(item);
                }
                Edit::Move { id, to } => {
                    let item = scene.iter_mut().find(|o| o.id == id).ok_or(MISSING)?;
                    translate(item, map(to).ok_or(BOUNDS)?)?;
                }
                Edit::Erase { id } => {
                    if !scene.iter().any(|o| o.id == id) {
                        return Err(MISSING);
                    }
                    scene.retain(|o| o.id != id && !o.anchors(&id));
                }
                Edit::Clear {} => scene.clear(),
                Edit::Undo {} => {
                    let last = self
                        .undo
                        .pop_back()
                        .ok_or("Nothing to undo on this display.")?;
                    self.redo
                        .push_back(std::mem::replace(&mut self.scene, last));
                    return Ok(());
                }
                Edit::Redo {} => {
                    let next = self
                        .redo
                        .pop_back()
                        .ok_or("Nothing to redo on this display.")?;
                    self.undo
                        .push_back(std::mem::replace(&mut self.scene, next));
                    return Ok(());
                }
            }
            if scene.len() > MAX_SHAPES {
                return Err("At most 64 annotations per display.");
            }
        }
        resolve(&scene)?;
        if scene != self.scene {
            self.redo.clear();
            if self.undo.len() >= HISTORY {
                self.undo.pop_front();
            }
            self.undo
                .push_back(std::mem::replace(&mut self.scene, scene));
        }
        Ok(())
    }
}
fn translate(object: &mut Shape, to: Point) -> Result<(), Failure> {
    if object.attached() {
        return Err("Move the connected node or replace the connector.");
    }
    let first = object.points[0];
    for p in &mut object.points {
        for i in 0..2 {
            p[i] = i32::try_from(i64::from(p[i]) - i64::from(first[i]) + i64::from(to[i]))
                .map_err(|_| BOUNDS)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn diagram() -> Value {
        json!([
            {"op":"put","id":"box","kind":"rect","points":[[310,260],[110,160]],"fill":true,"color":"#ffA300"},
            {"op":"put","id":"tip","kind":"label","points":[[150,65]],"text":"打开设置","font_size":18},
            {"op":"put","id":"edge","kind":"polyline","source":{"port":"top","id":"box"},"target":{"port":"center","id":"tip"},"points":[[210,65]],"arrow":true}
        ])
    }
    #[test]
    fn annotation_ports_follow_display_offsets_moves_and_transaction_history() {
        let mut c = Canvas::default();
        let map = |[x, y]: [i32; 2]| Some([x - 1200, y + 31]);
        c.apply(&diagram(), map).unwrap();
        assert_eq!(labels(&diagram()), vec!["打开设置"]);
        assert_eq!(c.shapes()[0].color, [255, 163, 0]);
        let mut link = c.shapes()[2].clone();
        link.snap_labels(|id| (id == "tip").then_some([-1120, 74, -980, 118]));
        assert_eq!(link.points.last(), Some(&[-1050, 118]));
        assert_eq!(
            c.shapes()[2].points,
            vec![[-990, 191], [-990, 96], [-1050, 96]]
        );
        c.apply(&json!([{"op":"move","id":"box","to":[230,375]},{"op":"copy","id":"tip","new_id":"caption","to":[300,150]}]),map).unwrap();
        assert_eq!(c.shapes()[2].points[0], [-870, 406]);
        assert_eq!(c.shapes()[3].points[0], [-900, 181]);
        let snapshot = c.shapes();
        c.apply(&json!([{"op":"erase","id":"box"}]), map).unwrap();
        assert_eq!(c.shapes().len(), 2);
        c.apply(&json!([{"op":"undo"}]), map).unwrap();
        assert_eq!(c.shapes(), snapshot);
        c.apply(&json!([{"op":"redo"}]), map).unwrap();
        assert_eq!(c.shapes().len(), 2);
        c.apply(&json!([{"op":"undo"}]), map).unwrap();
        c.apply(&json!([{"op":"clear"}]), map).unwrap();
        assert!(c.shapes().is_empty());
        assert!(c.apply(&json!([{"op":"redo"}]), map).is_err());
        c.apply(&json!([{"op":"undo"}]), map).unwrap();
        assert_eq!(c.shapes(), snapshot);
    }
    #[test]
    fn annotation_failure_does_not_partial_commit_or_follow_dangling_edges() {
        let mut canvas = Canvas::default();
        canvas.apply(&diagram(), Some).unwrap();
        let original = canvas.shapes();
        for invalid in [
            json!([{"op":"clear"},{"op":"undo"}]),
            json!([{"op":"clear"},{"op":"move","id":"box","to":[0,0]}]),
            json!([{"op":"put","id":"m","kind":"label","text":"点击允许","points":[[10,10]]}]),
            json!([{"op":"clear","click":true}]),
            json!([{"op":"put","kind":"circle","id":"r","points":[[1,1],[9,1001]]}]),
            json!([{"op":"put","kind":"line","id":"l","source":{"id":"edge","port":"center"},"points":[[5,6]]}]),
            json!([{"op":"put","kind":"line","id":"l","target":{"id":"l","port":"top"},"points":[[1,1]]}]),
            json!([{"op":"move","id":"edge","to":[17,19]}]),
            json!([{"op":"put","kind":"line","id":"x","points":[[1,1],[1,1]]}]),
        ] {
            assert!(canvas.apply(&invalid, Some).is_err(), "{invalid}");
            assert_eq!(canvas.shapes(), original);
        }
        assert!(canvas.apply(&json!([{"op":"clear"},{"op":"put","kind":"circle","id":"x","points":[[20,30],[90,75]]}]),|p|(p[0]<80).then_some(p)).is_err());
        assert_eq!(canvas.shapes(), original);
        canvas.apply(&json!([{"op":"undo"}]), Some).unwrap();
        assert!(canvas.shapes().is_empty());
    }
    #[test]
    fn annotation_history_is_bounded_and_per_display() {
        let mut first = Canvas::default();
        let mut second = Canvas::default();
        second.apply(&diagram(), Some).unwrap();
        for x in 0..48 {
            first
                .apply(
                    &json!([{"op":"put","kind":"circle","id":"a","points":[[x,1],[100,100]]}]),
                    Some,
                )
                .unwrap();
        }
        assert_eq!(first.undo.len(), HISTORY);
        for _ in 0..HISTORY {
            first.apply(&json!([{"op":"undo"}]), Some).unwrap();
        }
        assert!(first.apply(&json!([{"op":"undo"}]), Some).is_err());
        assert_eq!(second.shapes().len(), 3);
    }
}
