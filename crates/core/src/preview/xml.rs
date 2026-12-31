//! Shared bounded tree for WordprocessingML and PresentationML preview parts.
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use std::collections::HashMap;

pub(super) const MAX_XML_BYTES: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, Default)]
pub(super) struct XmlNode {
    pub(super) name: String,
    pub(super) attrs: HashMap<String, String>,
    pub(super) children: Vec<XmlNode>,
    pub(super) text: String,
    pub(super) source_paragraph: Option<u32>,
    pub(super) source_table: Option<u32>,
    pub(super) source_row: Option<u32>,
}

impl XmlNode {
    pub(super) fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.get(name).map(String::as_str)
    }

    pub(super) fn child(&self, name: &str) -> Option<&XmlNode> {
        self.children.iter().find(|child| child.name == name)
    }

    pub(super) fn children_named<'a>(
        &'a self,
        name: &'a str,
    ) -> impl Iterator<Item = &'a XmlNode> + 'a {
        self.children.iter().filter(move |child| child.name == name)
    }

    pub(super) fn text_content(&self) -> String {
        let mut out = self.text.clone();
        for child in &self.children {
            out.push_str(&child.text_content());
        }
        out
    }
}

fn local_name(bytes: &[u8]) -> String {
    let raw = String::from_utf8_lossy(bytes);
    raw.rsplit(':').next().unwrap_or(raw.as_ref()).to_string()
}

fn attrs_for(
    reader: &Reader<&[u8]>,
    event: &BytesStart<'_>,
) -> Result<HashMap<String, String>, String> {
    let mut attrs = HashMap::new();
    for attr in event.attributes().with_checks(false) {
        let attr = attr.map_err(|e| e.to_string())?;
        let key = local_name(attr.key.as_ref());
        let value = attr
            .decoded_and_normalized_value(XmlVersion::Implicit1_0, reader.decoder())
            .map_err(|e| e.to_string())?
            .to_string();
        attrs.insert(key, value);
    }
    Ok(attrs)
}

pub(super) fn parse_xml(xml: &str) -> Result<XmlNode, String> {
    if xml.len() > MAX_XML_BYTES {
        return Err("XML exceeds the preview budget".into());
    }
    // Tiny ZIP members can expand into enormous trees. Bound the arena and
    // recursion depth before allocating nodes or visiting descendants.
    let mut nodes = 0;
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut buffer = Vec::new();
    let mut stack = vec![XmlNode {
        name: "__root".to_string(),
        ..XmlNode::default()
    }];

    loop {
        buffer.clear();
        match reader.read_event_into(&mut buffer) {
            Ok(event @ (Event::Start(_) | Event::Empty(_))) => {
                nodes += 1;
                if nodes > 500_000 || stack.len() > 128 {
                    return Err("XML exceeds the preview tree budget".into());
                }
                let (event, empty) = match event {
                    Event::Start(event) => (event, false),
                    Event::Empty(event) => (event, true),
                    _ => unreachable!(),
                };
                let node = XmlNode {
                    name: local_name(event.local_name().as_ref()),
                    attrs: attrs_for(&reader, &event)?,
                    ..XmlNode::default()
                };
                if empty {
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(node);
                    }
                } else {
                    stack.push(node);
                }
            }
            Ok(Event::Text(event)) => {
                if let Some(node) = stack.last_mut() {
                    let decoded = event.decode().map_err(|e| e.to_string())?;
                    node.text.push_str(&decoded);
                }
            }
            Ok(Event::GeneralRef(event)) => {
                let node = stack.last_mut().expect("XML root");
                if let Some(ch) = event.resolve_char_ref().map_err(|e| e.to_string())? {
                    node.text.push(ch);
                } else {
                    let name = event.decode().map_err(|e| e.to_string())?;
                    let text = quick_xml::escape::resolve_predefined_entity(&name)
                        .ok_or_else(|| "Unsupported XML entity".to_owned())?;
                    node.text.push_str(text);
                }
            }
            Ok(Event::DocType(_)) => {
                return Err("Document types are not supported in Office XML".into())
            }
            Ok(Event::CData(event)) => {
                if let Some(node) = stack.last_mut() {
                    node.text.push_str(&String::from_utf8_lossy(event.as_ref()));
                }
            }
            Ok(Event::End(_)) if stack.len() > 1 => {
                let node = stack.pop().expect("stack has node");
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                }
            }
            Ok(Event::Eof) if stack.len() == 1 => break,
            Ok(Event::Eof) => return Err("Truncated Office XML".into()),
            Err(e) => return Err(e.to_string()),
            _ => {}
        }
    }

    stack
        .pop()
        .ok_or_else(|| "XML parser stack ended empty".to_string())
}
