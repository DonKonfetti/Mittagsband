//! JSON-Schemas der Eingaben aus den Rust-Typen des Kerns, so flach, wie Agenten sie zuverlässig
//! verstehen: ohne Verweise und ohne `null`-Varianten. Fehlende Felder sind trotzdem freiwillig.
use mittagsband_core::application::{MAX_OPERATIONS, Operation};
use schemars::{
    JsonSchema, Schema, SchemaGenerator,
    generate::SchemaSettings,
    transform::{RecursiveTransform, Transform},
};
use serde_json::{Map, Value, json};

pub fn of<T: JsonSchema>() -> Map<String, Value> {
    finish(generator().into_root_schema_for::<T>())
}

fn generator() -> SchemaGenerator {
    let mut settings = SchemaSettings::draft2020_12();
    settings.inline_subschemas = true;
    settings.meta_schema = None;
    settings
        .transforms
        .push(Box::new(RecursiveTransform(simplify)));
    settings.into_generator()
}

fn finish(mut schema: Schema) -> Map<String, Value> {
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

/// Eingabe von `prepare_changes` und dazu als Text, welche Felder zu welcher Operation gehören.
///
/// Alle Operationen teilen sich ein Objekt: Codex kürzt Schemas über 5.000 Bytes und entfernt
/// dabei zuerst alle Beschreibungen, und 16 Alternativen wären weit größer. Aus demselben Grund
/// sind Felder in `students` und `offers` nur beschrieben, wenn es sie nicht auch außen gibt.
pub fn operations() -> (Map<String, Value>, String) {
    let mut generator = generator();
    let mut fields = Map::new();
    let mut usage = vec![];
    for (name, mut schema) in Operation::schemas(&mut generator) {
        RecursiveTransform(simplify).transform(&mut schema);
        let schema = schema.to_value();
        let required = schema["required"].as_array().into_iter().flatten();
        let required: Vec<_> = required.filter_map(Value::as_str).collect();
        let mut optional = vec![];
        for (field, description) in schema["properties"].as_object().into_iter().flatten() {
            if !required.contains(&field.as_str()) {
                optional.push(field.as_str());
            }
            let known = fields.entry(field.as_str()).or_insert(Value::Null);
            // Beschrieben ist ein Feld nur einmal.
            if known.get("description").is_none() {
                *known = description.clone();
            }
        }
        let mut parts = required.join(", ");
        if !optional.is_empty() {
            parts = format!("{parts} [{}]", optional.join(", "));
        }
        usage.push(format!("{name}: {}", parts.trim_start()));
    }
    let outer: Vec<_> = fields.keys().cloned().collect();
    for list in ["students", "offers"] {
        let inner = &mut fields[list]["items"];
        for name in &outer {
            if let Some(field) = inner["properties"].get_mut(name) {
                *field = kind(field);
            }
        }
    }
    for field in fields.values_mut().filter_map(Value::as_object_mut) {
        // Leer zu lassen ist dasselbe, wie das Feld wegzulassen. Unbekannte Felder nennt der Kern.
        for name in ["default", "additionalProperties"] {
            field.remove(name);
        }
        if let Some(inner) = field.get_mut("items").and_then(Value::as_object_mut) {
            inner.remove("additionalProperties");
        }
    }
    let op = json!({
        "type": "string",
        "enum": Operation::NAMES,
        "description": "Welche Felder dazugehören, steht in der Beschreibung des Werkzeugs.",
    });
    fields.insert("op".into(), op);
    let schema = json!({
        "type": "object",
        "properties": {
            "base_revision": {
                "type": "string",
                "description": "revision aus get_overview oder der letzten Antwort",
            },
            "operations": {
                "type": "array",
                "description": "Wirken nacheinander.",
                "minItems": 1,
                "maxItems": MAX_OPERATIONS,
                "items": {
                    "type": "object",
                    "properties": fields,
                    "required": ["op"],
                    "additionalProperties": false,
                },
            },
        },
        "required": ["base_revision", "operations"],
        "additionalProperties": false,
    });
    let schema = match schema {
        Value::Object(schema) => schema,
        _ => Map::new(),
    };
    (schema, usage.join("\n"))
}

/// Nur der Typ eines Feldes, bei Listen auch der ihrer Einträge.
fn kind(schema: &Value) -> Value {
    let mut kind = json!({"type": schema["type"]});
    if let Some(items) = schema.get("items") {
        kind["items"] = json!({"type": items["type"]});
    }
    kind
}
