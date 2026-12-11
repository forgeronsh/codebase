//! The JSON document is a contract: any field renamed, removed, retyped or made nullable changes
//! its schema version.
//!
//! The shape is read from the Rust types of the document, through the JSON Schema that
//! [`schema`] derives from them, so a path no fixture takes is held too. It lists every path
//! (`a.b`, `a[].c`) with the JSON types it may hold (`integer` apart from `number`, `null` for a
//! nullable value, `absent` for a key that may be left out). The golden file of a version records
//! that shape and is written by the code: `CODEBASE_GOLDEN=write cargo test -p codebase-core
//! --test report` creates the file of a new version, and adds new paths to the file of the current
//! one. Nothing else is ever written: a path or a type taken away, or a new type on a path that
//! exists, needs a new version. The range of an integer is not part of the shape: the contract
//! leaves an integer's sign and width free within a version (see `json.rs`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use codebase_core::diagnostics::json::{SCHEMA, schema, to_json};
use serde_json::Value;

use crate::fixture::{fixture, fixture_with_failed};

type Shape = BTreeMap<String, BTreeSet<String>>;

fn insert(shape: &mut Shape, path: &str, kind: &str) {
    shape
        .entry(path.to_owned())
        .or_default()
        .insert(kind.to_owned());
}

fn child(path: &str, key: &str) -> String {
    if path == "$" {
        key.to_owned()
    } else {
        format!("{path}.{key}")
    }
}

/// The shape a JSON Schema allows, `$ref`s resolved against its `$defs`.
fn schema_shape(schema: &Value) -> Shape {
    fn walk(node: &Value, path: &str, root: &Value, shape: &mut Shape) {
        if let Some(reference) = node.get("$ref").and_then(Value::as_str) {
            let name = reference.trim_start_matches("#/$defs/");
            walk(&root["$defs"][name], path, root, shape);
        }
        for key in ["anyOf", "oneOf", "allOf"] {
            for branch in node
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                walk(branch, path, root, shape);
            }
        }
        let kinds: Vec<&str> = match node.get("type") {
            Some(Value::String(kind)) => vec![kind.as_str()],
            Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).collect(),
            _ => Vec::new(),
        };
        for kind in kinds {
            insert(shape, path, kind);
            if kind == "object" {
                let required: BTreeSet<&str> = node
                    .get("required")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                for (key, property) in node
                    .get("properties")
                    .and_then(Value::as_object)
                    .into_iter()
                    .flatten()
                {
                    let inner = child(path, key);
                    if !required.contains(key.as_str()) {
                        insert(shape, &inner, "absent");
                    }
                    walk(property, &inner, root, shape);
                }
                if node
                    .get("additionalProperties")
                    .is_some_and(|extra| extra != &Value::Bool(false))
                {
                    insert(shape, &child(path, "*"), "any");
                }
            }
            if kind == "array"
                && let Some(items) = node.get("items")
            {
                walk(items, &format!("{path}[]"), root, shape);
            }
        }
    }
    let mut shape = Shape::new();
    walk(schema, "$", schema, &mut shape);
    shape
}

/// The shape one document takes, integers apart from other numbers.
fn document_shape(value: &Value) -> Shape {
    fn walk(value: &Value, path: &str, shape: &mut Shape) {
        let kind = match value {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(number) if number.is_f64() => "number",
            Value::Number(_) => "integer",
            Value::String(_) => "string",
            Value::Array(items) => {
                for item in items {
                    walk(item, &format!("{path}[]"), shape);
                }
                "array"
            }
            Value::Object(fields) => {
                for (key, field) in fields {
                    walk(field, &child(path, key), shape);
                }
                "object"
            }
        };
        insert(shape, path, kind);
    }
    let mut shape = Shape::new();
    walk(value, "$", &mut shape);
    shape
}

fn pairs(shape: &Shape) -> impl Iterator<Item = (&String, &String)> {
    shape
        .iter()
        .flat_map(|(path, kinds)| kinds.iter().map(move |kind| (path, kind)))
}

/// What the golden file of a version says of the current shape: `Ok(None)` when they agree,
/// `Ok(Some(golden))` for the file to write when only new paths appear and writing is asked, and
/// otherwise every difference.
fn judge(
    golden: Option<&Shape>,
    current: &Shape,
    write: bool,
) -> Result<Option<Shape>, Vec<String>> {
    let Some(golden) = golden else {
        return if write {
            Ok(Some(current.clone()))
        } else {
            Err(vec![format!("no golden file for {SCHEMA}")])
        };
    };
    let mut breaking: Vec<String> = pairs(golden)
        .filter(|(path, kind)| {
            current
                .get(*path)
                .is_none_or(|kinds| !kinds.contains(*kind))
        })
        .map(|(path, kind)| format!("{path}: {kind} is gone"))
        .collect();
    breaking.extend(
        pairs(current)
            .filter(|(path, kind)| {
                golden
                    .get(*path)
                    .is_some_and(|kinds| !kinds.contains(*kind))
            })
            .map(|(path, kind)| format!("{path}: {kind} is new on an existing path")),
    );
    if !breaking.is_empty() {
        return Err(breaking);
    }
    let added: Vec<String> = current
        .keys()
        .filter(|path| !golden.contains_key(*path))
        .map(|path| format!("{path}: a new path"))
        .collect();
    match (added.is_empty(), write) {
        (true, _) => Ok(None),
        (false, true) => Ok(Some(current.clone())),
        (false, false) => Err(added),
    }
}

fn golden_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/report/golden")
        .join(format!("{}.json", SCHEMA.replace('/', "-")))
}

/// The fixture with uncovered files and failed providers, so that every array of the document
/// holds a value.
fn document() -> Value {
    serde_json::from_str(&to_json(&fixture_with_failed()).unwrap()).unwrap()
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
    let current = schema_shape(&schema());
    let path = golden_path();
    let golden: Option<Shape> = std::fs::read_to_string(&path)
        .ok()
        .map(|text| serde_json::from_str(&text).unwrap());
    let write = std::env::var("CODEBASE_GOLDEN").as_deref() == Ok("write");
    match judge(golden.as_ref(), &current, write) {
        Ok(None) => {}
        Ok(Some(golden)) => {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder).unwrap();
            }
            std::fs::write(&path, serde_json::to_string_pretty(&golden).unwrap() + "\n").unwrap();
        }
        Err(differences) => panic!(
            "{SCHEMA} against {}: {differences:#?}\nA new path is recorded with \
             CODEBASE_GOLDEN=write; anything else needs a new schema version.",
            path.display()
        ),
    }
}

#[test]
fn the_document_fits_the_shape_of_its_types() {
    let allowed = schema_shape(&schema());
    let outside: Vec<String> = pairs(&document_shape(&document()))
        .filter(|(path, kind)| {
            allowed.get(*path).is_none_or(|kinds| {
                !(kinds.contains(*kind) || *kind == "integer" && kinds.contains("number"))
            })
        })
        .map(|(path, kind)| format!("{path}: {kind}"))
        .collect();
    assert!(outside.is_empty(), "{outside:#?}");
    // Every key is written, null or not: no field of the document may be left out.
    let absent: Vec<&String> = pairs(&allowed)
        .filter(|(_, kind)| *kind == "absent")
        .map(|(path, _)| path)
        .collect();
    assert!(absent.is_empty(), "{absent:#?}");
}

fn with(shape: &Shape, path: &str, change: impl FnOnce(&mut BTreeSet<String>)) -> Shape {
    let mut changed = shape.clone();
    change(changed.get_mut(path).unwrap());
    changed
}

#[test]
fn the_judge_refuses_every_change_but_a_new_path_even_when_writing() {
    let golden = schema_shape(&schema());
    let integer_to_float = with(&golden, "summary.duration_ms", |kinds| {
        kinds.remove("integer");
        kinds.insert("number".to_owned());
    });
    let nullable_duration = with(&golden, "summary.duration_ms", |kinds| {
        kinds.insert("null".to_owned());
    });
    let nullable_provider = with(&golden, "diagnostics[].provider", |kinds| {
        kinds.insert("null".to_owned());
    });
    let left_out = with(&golden, "next", |kinds| {
        kinds.insert("absent".to_owned());
    });
    let mut renamed = golden.clone();
    let rule = renamed.remove("diagnostics[].rule").unwrap();
    renamed.insert("diagnostics[].rule_id".to_owned(), rule);
    for (case, changed) in [
        ("A1, an integer becomes a float", &integer_to_float),
        ("A2, a field becomes nullable", &nullable_duration),
        ("A3, a field becomes nullable", &nullable_provider),
        ("a field may be left out", &left_out),
        ("a field is renamed", &renamed),
    ] {
        for write in [false, true] {
            assert!(
                judge(Some(&golden), changed, write).is_err(),
                "{case}, write {write}: accepted"
            );
        }
    }
    let mut added = golden.clone();
    insert(&mut added, "summary.notes", "integer");
    assert!(judge(Some(&golden), &added, false).is_err());
    assert_eq!(judge(Some(&golden), &added, true), Ok(Some(added.clone())));
    assert_eq!(judge(Some(&golden), &golden, false), Ok(None));
}

#[test]
fn the_shape_of_the_types_holds_what_no_fixture_shows() {
    let shape = schema_shape(&schema());
    let kinds = |path: &str| -> Vec<&str> { shape[path].iter().map(String::as_str).collect() };
    // Integers are told from other numbers, and nullable fields say so whatever the fixture holds.
    assert_eq!(kinds("summary.duration_ms"), ["integer"]);
    assert_eq!(kinds("exit"), ["integer"]);
    assert_eq!(kinds("diagnostics[].fix.summary"), ["null", "string"]);
    assert_eq!(kinds("diagnostics[].provider"), ["string"]);
}

/// What in the source of the document could make it differ from the schema of its types: a serde
/// attribute that schemars does not mirror, a schemars attribute that changes the schema alone, or
/// a hand-written `Serialize`. A plain `rename = "..."` is mirrored by schemars, so the golden
/// file sees it; anything else would let the document and the shape drift apart unseen.
fn drift_risks(source: &str) -> Vec<String> {
    let code: String = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut risks = Vec::new();
    for (opening, allowed) in [("#[serde(", "rename = \""), ("#[schemars(", "title = \"")] {
        for (start, _) in code.match_indices(opening) {
            let rest = &code[start + opening.len()..];
            let inner = rest.find(")]").map_or(rest, |end| &rest[..end]).trim();
            let plain = inner.len() > allowed.len()
                && inner.starts_with(allowed)
                && inner.ends_with('"')
                && inner[allowed.len()..inner.len() - 1]
                    .chars()
                    .all(|c| c != '"' && c != ',');
            if !plain {
                risks.push(format!("{opening}{inner})]"));
            }
        }
    }
    for line in code.lines() {
        let line = line.trim();
        if line.starts_with("impl") && line.contains("Serialize for") {
            risks.push(line.to_owned());
        }
        if line.contains("Serializer") || line.contains("serde_with") {
            risks.push(line.to_owned());
        }
    }
    risks
}

#[test]
fn the_document_is_written_by_derive_alone() {
    let source = include_str!("../../src/diagnostics/json.rs");
    assert!(
        source.contains("struct Document"),
        "not the document's source"
    );
    let risks = drift_risks(source);
    assert!(
        risks.is_empty(),
        "json.rs may write a document its schema does not describe: {risks:#?}"
    );
}

#[test]
fn the_drift_guard_refuses_what_changes_the_output() {
    let derived = "#[derive(Serialize, JsonSchema)]\nstruct Fixable {\n    safe: u32,\n";
    let rename = "    #[serde(rename = \"unsafe\")]\n    unsafe_: u32,\n}\n";
    assert_eq!(
        drift_risks(&format!("{derived}{rename}")),
        Vec::<String>::new()
    );
    assert_eq!(
        drift_risks("// #[serde(skip)] in a comment is not code\n"),
        Vec::<String>::new()
    );
    for case in [
        "    #[serde(skip)]\n",
        "    #[serde(skip_serializing_if = \"Option::is_none\")]\n",
        "    #[serde(serialize_with = \"as_text\")]\n",
        "    #[serde(flatten)]\n",
        "    #[serde(\n        skip\n    )]\n",
        "    #[serde(rename = \"a\", skip)]\n",
        "    #[serde(rename(serialize = \"a\"))]\n",
        "#[serde(rename_all = \"camelCase\")]\n",
        "#[serde(untagged)]\n",
        "    #[schemars(with = \"String\")]\n",
        "impl Serialize for Summary {\n",
        "impl<'a> serde::Serialize for Tool<'a> {\n",
        "fn as_text<S: Serializer>(value: &u32, serializer: S) -> Result<S::Ok, S::Error> {\n",
    ] {
        assert!(
            !drift_risks(&format!("{derived}{case}}}\n")).is_empty(),
            "accepted: {case}"
        );
    }
}
