//! JSON-Schemas der Eingaben aus den Rust-Typen des Kerns, so flach, wie Agenten sie zuverlässig
//! verstehen: ohne Verweise und ohne `null`-Varianten. Fehlende Felder sind trotzdem freiwillig.
use schemars::{JsonSchema, Schema, generate::SchemaSettings, transform::RecursiveTransform};
use serde_json::{Map, Value};

pub fn of<T: JsonSchema>() -> Map<String, Value> {
    let mut settings = SchemaSettings::draft2020_12();
    settings.inline_subschemas = true;
    settings.meta_schema = None;
    settings
        .transforms
        .push(Box::new(RecursiveTransform(simplify)));
    let mut schema = settings.into_generator().into_root_schema_for::<T>();
    // Den Zweck nennt schon das Werkzeug.
    for name in ["title", "description"] {
        schema.remove(name);
    }
    let mut schema = match schema.to_value() {
        Value::Object(schema) => schema,
        _ => Map::new(),
    };
    schema
        .entry("properties")
        .or_insert_with(|| Map::new().into());
    schema
}

fn simplify(schema: &mut Schema) {
    let Some(schema) = schema.as_object_mut() else {
        return;
    };
    // Rust-Zahlentypen und Eigenheiten von serde sagen dem Agenten nichts.
    for name in ["format", "writeOnly"] {
        schema.remove(name);
    }
    if schema.get("default").is_some_and(Value::is_null) {
        schema.remove("default");
    }
    if let Some(Value::Array(types)) = schema.get_mut("type") {
        types.retain(|t| t != "null");
        if let [only] = types.as_slice() {
            let only = only.clone();
            schema.insert("type".into(), only);
        }
    }
    if let Some(Value::Array(values)) = schema.get_mut("enum") {
        values.retain(|v| !v.is_null());
    }
    if let Some(Value::Array(variants)) = schema.get_mut("anyOf") {
        variants.retain(|v| v.get("type").is_none_or(|t| t != "null"));
        if let [Value::Object(only)] = variants.as_slice() {
            let only = only.clone();
            schema.remove("anyOf");
            for (key, value) in only {
                // Die Beschreibung des Feldes ist genauer als die des Typs.
                schema.entry(key).or_insert(value);
            }
        }
    }
}
