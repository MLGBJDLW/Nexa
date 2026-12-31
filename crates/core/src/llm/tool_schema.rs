//! Project function declarations at provider boundaries. Host execution validates
//! arguments against the original registered schema.
use serde_json::{json, Map, Value};

const ROOT_COMBINATORS: [&str; 3] = ["oneOf", "anyOf", "allOf"];
const ROOT_LITERALS: [&str; 3] = ["const", "enum", "not"];

pub(crate) fn object_parameters(schema: &Value) -> Value {
    object_parameters_view(schema).into_owned()
}

pub(crate) fn object_parameters_view(schema: &Value) -> std::borrow::Cow<'_, Value> {
    use std::borrow::Cow;
    if schema.get("type").and_then(Value::as_str) == Some("object")
        && !ROOT_COMBINATORS
            .into_iter()
            .chain(ROOT_LITERALS)
            .chain(["$ref"])
            .any(|key| schema.get(key).is_some())
    {
        return Cow::Borrowed(schema);
    }
    // Local references can form cycles or expand the same branches repeatedly.
    let mut remaining = 512;
    Cow::Owned(Value::Object(object_shape(
        schema,
        schema,
        0,
        &mut remaining,
    )))
}

// Realtime and local tool templates need a plain object at the root. Leave
// nested schemas intact, including properties whose names are schema keywords.
fn object_shape(
    schema: &Value,
    root: &Value,
    depth: usize,
    remaining: &mut usize,
) -> Map<String, Value> {
    if *remaining == 0 || depth > 32 {
        return Map::from_iter([
            ("type".into(), json!("object")),
            ("properties".into(), json!({})),
        ]);
    }
    *remaining -= 1;
    let mut out = schema.as_object().cloned().unwrap_or_default();
    out.insert("type".into(), json!("object"));
    if !out.get("properties").is_some_and(Value::is_object) {
        out.insert("properties".into(), json!({}));
    }

    if let Some(reference) = out.remove("$ref") {
        if let Some(target) = reference
            .as_str()
            .and_then(|r| r.strip_prefix('#'))
            .and_then(|p| root.pointer(p))
        {
            let target = Value::Object(object_shape(target, root, depth + 1, remaining));
            merge_object_branches(&mut out, &[target], true);
        }
    }
    for key in ROOT_COMBINATORS {
        if let Some(Value::Array(branches)) = out.remove(key) {
            let branches: Vec<_> = branches
                .iter()
                .map(|b| Value::Object(object_shape(b, root, depth + 1, remaining)))
                .collect();
            merge_object_branches(&mut out, &branches, key == "allOf");
        }
    }
    let constants = out.remove("const").into_iter().chain(
        out.remove("enum")
            .and_then(|v| v.as_array().cloned())
            .into_iter()
            .flatten(),
    );
    let variants: Vec<_> = constants
        .filter_map(|value| {
            let object = value.as_object()?;
            let properties: Map<_, _> = object
                .iter()
                .map(|(name, value)| (name.clone(), json!({"const": value})))
                .collect();
            Some(json!({
                "properties": properties,
                "required": object.keys().collect::<Vec<_>>(),
                "additionalProperties": false,
            }))
        })
        .collect();
    if !variants.is_empty() {
        merge_object_branches(&mut out, &variants, false);
    }
    out.remove("not");
    out
}

pub(super) fn union_schema(mut variants: Vec<Value>) -> Value {
    variants.dedup();
    if variants.is_empty() {
        json!({})
    } else {
        json!({"anyOf":variants})
    }
}

pub(super) fn add_required(out: &mut Map<String, Value>, required: &[Value]) {
    let mut all = out
        .get("required")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let properties = out
        .get_mut("properties")
        .and_then(Value::as_object_mut)
        .expect("object properties");
    for field in required.iter().filter_map(Value::as_str) {
        properties.entry(field).or_insert_with(|| json!({}));
        let field = json!(field);
        if !all.contains(&field) {
            all.push(field);
        }
    }
    if !all.is_empty() {
        out.insert("required".into(), json!(all));
    }
}

pub(super) fn merge_object_branches(
    out: &mut Map<String, Value>,
    branches: &[Value],
    all_of: bool,
) {
    let mut names = std::collections::BTreeSet::new();
    for branch in branches {
        if let Some(properties) = branch.get("properties").and_then(Value::as_object) {
            names.extend(properties.keys().cloned());
        }
    }
    let properties = out
        .get_mut("properties")
        .and_then(Value::as_object_mut)
        .expect("object properties");
    for name in names {
        if properties.contains_key(&name) {
            continue;
        }
        let mut variants = Vec::new();
        for branch in branches {
            let constraint = branch
                .get("properties")
                .and_then(|p| p.get(&name))
                .or_else(|| {
                    (!all_of)
                        .then(|| branch.get("additionalProperties"))
                        .flatten()
                });
            match constraint {
                Some(Value::Bool(false)) => {}
                Some(value) if value.is_object() => variants.push(value.clone()),
                _ if !all_of => variants.push(json!({})),
                _ => {}
            }
        }
        let merged = if variants
            .iter()
            .any(|v| v.as_object().is_some_and(Map::is_empty))
        {
            json!({})
        } else if all_of || variants.windows(2).all(|pair| pair[0] == pair[1]) {
            variants.into_iter().next().unwrap_or_else(|| json!({}))
        } else {
            union_schema(variants)
        };
        properties.insert(name, merged);
    }
    let mut required = Vec::new();
    for (index, branch) in branches.iter().enumerate() {
        let fields = branch
            .get("required")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if all_of {
            required.extend(fields);
        } else if index == 0 {
            required = fields;
        } else {
            required.retain(|field| fields.contains(field));
        }
    }
    add_required(out, &required);
}

#[cfg(test)]
mod realtime_tests {
    use super::*;

    #[test]
    fn realtime_projects_root_alternatives_and_keeps_nested_schema_and_flat_arguments() {
        let original = json!({
            "properties":{"target":{"anyOf":[{"type":"string"},{"type":"integer"}]},"oneOf":{"type":"string"}},
            "required":["target"],
            "oneOf":[{"$ref":"#/$defs/click"},{"type":"object","properties":{"text":{"type":"string"}},"required":["text"]}],
            "allOf":[{"properties":{"action":{"type":"string"}},"required":["action"]}],
            "$defs":{"click":{"type":"object","properties":{"x":{"type":"number"}},"required":["x"]}},
            "not":{"required":["forbidden"]}
        });
        let projected = object_parameters(&original);
        assert_eq!(projected["type"], "object");
        assert_eq!(projected["required"], json!(["target", "action"]));
        assert_eq!(
            projected["properties"]["target"],
            original["properties"]["target"]
        );
        assert_eq!(
            projected["properties"]["oneOf"],
            original["properties"]["oneOf"]
        );
        for name in ["x", "text", "action"] {
            assert!(projected["properties"].get(name).is_some());
        }
        for key in ["oneOf", "allOf", "not"] {
            assert!(projected.get(key).is_none());
        }
        assert_eq!(object_parameters(&projected), projected);
        let fixed = object_parameters(&json!({"const":{"mode":"fixed"}}));
        assert_eq!(fixed["properties"]["mode"]["const"], "fixed");
        assert_eq!(fixed["required"], json!(["mode"]));
    }
}
