//! The JSON document is a contract: any field renamed, removed or retyped changes its schema
//! version. The golden file of a version records the shape of the document (every path and the
//! JSON types seen there) and is written by the code: `CODEBASE_GOLDEN=write cargo test -p
//! codebase-core --test report` creates the file of a new version, and adds new fields to the file
//! of the current one. It never takes a path or a type away: that needs a new version.
//!
//! The shape is read from the fixture, so the fixture holds every field both set and absent.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use codebase_core::diagnostics::json::{SCHEMA, to_json};
use serde_json::Value;

use crate::fixture::fixture;

type Shape = BTreeMap<String, BTreeSet<String>>;

/// Every path of the document (`a.b`, `a[].c`) with the JSON types found there.
fn shape(value: &Value) -> Shape {
    fn walk(value: &Value, path: &str, shape: &mut Shape) {
        let kind = match value {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Array(items) => {
                for item in items {
                    walk(item, &format!("{path}[]"), shape);
                }
                "array"
            }
            Value::Object(fields) => {
                for (key, field) in fields {
                    let inner = if path.is_empty() {
                        key.clone()
                    } else {
                        format!("{path}.{key}")
                    };
                    walk(field, &inner, shape);
                }
                "object"
            }
        };
        shape
            .entry(if path.is_empty() {
                "$".to_owned()
            } else {
                path.to_owned()
            })
            .or_default()
            .insert(kind.to_owned());
    }
    let mut shape = Shape::new();
    walk(value, "", &mut shape);
    shape
}

/// The `path: type` pairs of `of` that `against` lacks.
fn lacking(of: &Shape, against: &Shape) -> Vec<String> {
    of.iter()
        .flat_map(|(path, kinds)| kinds.iter().map(move |kind| (path, kind)))
        .filter(|(path, kind)| {
            against
                .get(*path)
                .is_none_or(|kinds| !kinds.contains(*kind))
        })
        .map(|(path, kind)| format!("{path}: {kind}"))
        .collect()
}

fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/report/golden")
        .join(format!("{}.json", SCHEMA.replace('/', "-")))
}

fn document() -> Value {
    serde_json::from_str(&to_json(&fixture()).unwrap()).unwrap()
}

#[test]
fn the_document_names_its_schema_version_first() {
    // Parsed back, the keys are sorted: the order is read from the text.
    let text = to_json(&fixture()).unwrap();
    let first_key = text.trim_start_matches(['{', '\n', ' ']);
    assert!(first_key.starts_with("\"schema\""), "{text}");
    assert_eq!(document()["schema"], SCHEMA);
    let (name, version) = SCHEMA.split_once("/v").unwrap();
    assert_eq!(name, "codebase.diagnostics");
    assert!(version.parse::<u32>().unwrap() >= 1);
}

#[test]
fn the_shape_changes_only_with_the_schema_version() {
    let current = shape(&document());
    let path = golden_path();
    let golden: Option<Shape> = std::fs::read_to_string(&path)
        .ok()
        .map(|text| serde_json::from_str(&text).unwrap());
    let removed = golden.as_ref().map(|golden| lacking(golden, &current));
    assert!(
        removed.as_ref().is_none_or(Vec::is_empty),
        "{SCHEMA}: fields renamed, removed or retyped without a new schema version: {removed:#?}"
    );
    let added = golden.as_ref().map_or_else(
        || vec!["the whole document".to_owned()],
        |golden| lacking(&current, golden),
    );
    if added.is_empty() {
        return;
    }
    if std::env::var("CODEBASE_GOLDEN").as_deref() == Ok("write") {
        let mut merged = golden.unwrap_or_default();
        for (field, kinds) in current {
            merged.entry(field).or_default().extend(kinds);
        }
        std::fs::write(&path, serde_json::to_string_pretty(&merged).unwrap() + "\n").unwrap();
        return;
    }
    panic!(
        "{SCHEMA}: not in the golden file {}: {added:#?}\nrecord them with CODEBASE_GOLDEN=write",
        path.display()
    );
}

#[test]
fn the_check_sees_a_renamed_a_removed_and_a_retyped_field() {
    let original = document();
    let current = shape(&original);
    let mutate = |change: &dyn Fn(&mut Value)| {
        let mut changed = original.clone();
        change(&mut changed);
        lacking(&current, &shape(&changed))
    };
    let rename_rule = |document: &mut Value| {
        for diagnostic in document["diagnostics"].as_array_mut().unwrap() {
            let diagnostic = diagnostic.as_object_mut().unwrap();
            let rule = diagnostic.remove("rule").unwrap();
            diagnostic.insert("rule_id".to_owned(), rule);
        }
    };
    assert_eq!(mutate(&rename_rule), vec!["diagnostics[].rule: string"]);
    assert_eq!(
        mutate(&|document| {
            document.as_object_mut().unwrap().remove("next");
        }),
        vec!["next: array", "next[]: string"]
    );
    assert_eq!(
        mutate(&|document| document["exit"] = Value::String("1".to_owned())),
        vec!["exit: number"]
    );
}
