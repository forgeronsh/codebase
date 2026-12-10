//! Field paths and shape messages shared by the parsers of the configuration and the adapters,
//! whose documents both hold a table of intentions keyed by name.

/// A message that names an intention, or the `intentions` table, written as something other
/// than a table, which the parser reports by its position only. `fields` names what an
/// intention holds, for the hint. `None` when the text is not TOML or its intentions are
/// tables, so the parser's own message stands.
pub(crate) fn shape_error(source: &str, fields: &str) -> Option<String> {
    let table: toml::Table = toml::from_str(source).ok()?;
    let intentions = table.get("intentions")?;
    let Some(intentions) = intentions.as_table() else {
        return Some(format!(
            "field `intentions` is {}, but it must be a table of intentions: \
             add a table such as [intentions.lint]",
            a_value(intentions)
        ));
    };
    intentions.iter().find_map(|(name, value)| {
        (!value.is_table()).then(|| {
            let path = intention_path(name);
            format!(
                "field `{path}` is {}, but an intention must be a table: \
                 write it as [{path}] with {fields}",
                a_value(value)
            )
        })
    })
}

/// The TOML type of a value, with its article, for a message.
pub(crate) fn a_value(value: &toml::Value) -> String {
    let kind = value.type_str();
    let article = if kind.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    };
    format!("{article} {kind}")
}

/// The path of an intention as TOML writes it, so that a name holding a dot does not read as
/// a nested field.
pub(crate) fn intention_path(name: &str) -> String {
    format!("intentions.{}", toml_key(name))
}

/// A key as TOML writes it: bare when it can be, quoted and escaped otherwise.
pub(crate) fn toml_key(key: &str) -> String {
    let bare = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if bare {
        return key.to_owned();
    }
    let mut quoted = String::with_capacity(key.len() + 2);
    quoted.push('"');
    for c in key.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\t' => quoted.push_str("\\t"),
            '\r' => quoted.push_str("\\r"),
            c if c.is_control() => quoted.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}
