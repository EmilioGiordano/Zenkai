use serde_json::Value;

const ROOT: &[&str] = &[
    "$schema",
    "language",
    "general",
    "appearance",
    "agents",
    "advanced",
    "keymap",
];
const GENERAL: &[&str] = &[
    "restore_session",
    "close_with_unsaved",
    "close_window_with_unsaved",
    "autosave_seconds",
    "rest_after_minutes",
    "markdown_opens_in",
    "check_for_updates",
    "status_summary",
    "formula_bar",
    "note_author",
    "sign_notes",
];
const APPEARANCE: &[&str] = &["mode", "dark_theme", "light_theme", "interface_scale"];
const AGENTS: &[&str] = &[
    "default",
    "servers",
    "permission",
    "external_agents",
    "confirm_elevated_at_start",
    "tool_calls",
];
const ADVANCED: &[&str] = &["xlsx_reader"];
const SERVER: &[&str] = &["name", "command", "args", "env"];

// A setting this version does not know, found in the file. It is kept so that writing
// the file back does not lose what a newer version put there.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct UnknownField {
    parent: Vec<String>,
    key: String,
    value: Value,
}

impl UnknownField {
    pub(crate) fn path(&self) -> String {
        let mut parts = self.parent.clone();
        parts.push(self.key.clone());
        parts.join(".")
    }
}

pub(crate) fn find(document: &Value) -> Vec<UnknownField> {
    let mut found = Vec::new();
    collect(document, &[], ROOT, &mut found);
    let sections: [(&str, &[&str]); 4] = [
        ("general", GENERAL),
        ("appearance", APPEARANCE),
        ("agents", AGENTS),
        ("advanced", ADVANCED),
    ];
    for (name, known) in sections {
        if let Some(section) = document.get(name) {
            collect(section, &[name], known, &mut found);
        }
    }
    if let Some(Value::Object(servers)) = document.pointer("/agents/servers") {
        for (id, server) in servers {
            collect(
                server,
                &["agents", "servers", id.as_str()],
                SERVER,
                &mut found,
            );
        }
    }
    found
}

fn collect(object: &Value, parent: &[&str], known: &[&str], found: &mut Vec<UnknownField>) {
    let Value::Object(entries) = object else {
        return;
    };
    found.extend(
        entries
            .iter()
            .filter(|(key, _)| !known.contains(&key.as_str()))
            .map(|(key, value)| UnknownField {
                parent: parent.iter().map(|segment| segment.to_string()).collect(),
                key: key.clone(),
                value: value.clone(),
            }),
    );
}

// A field whose parent is gone, such as one inside an agent the user removed, goes with it.
pub(crate) fn restore(document: &mut Value, fields: &[UnknownField]) {
    for field in fields {
        let parent = field
            .parent
            .iter()
            .try_fold(&mut *document, |node, segment| {
                node.get_mut(segment.as_str())
            });
        if let Some(Value::Object(entries)) = parent {
            entries.insert(field.key.clone(), field.value.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn the_known_keys_are_the_ones_the_schema_describes() {
        let schema: Value = serde_json::from_str(&Settings::schema_json().unwrap()).unwrap();
        let described = |properties: &Value| {
            let mut names: Vec<String> = properties.as_object().unwrap().keys().cloned().collect();
            names.sort_unstable();
            names
        };
        let sorted = |known: &[&str]| {
            let mut names: Vec<String> = known.iter().map(|name| name.to_string()).collect();
            names.sort_unstable();
            names
        };
        assert_eq!(described(&schema["properties"]), sorted(ROOT));
        let section = |name: &str| described(&schema["$defs"][name]["properties"]);
        assert_eq!(section("GeneralSettings"), sorted(GENERAL));
        assert_eq!(section("AppearanceSettings"), sorted(APPEARANCE));
        assert_eq!(section("AgentSettings"), sorted(AGENTS));
        assert_eq!(section("AdvancedSettings"), sorted(ADVANCED));
        assert_eq!(section("AgentServer"), sorted(SERVER));
    }

    #[test]
    fn a_field_is_found_with_the_path_it_was_written_at() {
        let document: Value = serde_json::from_str(
            r#"{ "extra": 1, "general": { "formula_bar": true, "ribbon": "on" },
                "agents": { "servers": { "a": { "name": "A", "command": "a", "cwd": "." } } } }"#,
        )
        .unwrap();
        let paths: Vec<String> = find(&document).iter().map(UnknownField::path).collect();
        assert_eq!(paths, ["extra", "general.ribbon", "agents.servers.a.cwd"]);
    }

    #[test]
    fn a_field_goes_back_only_where_its_parent_still_exists() {
        let document: Value = serde_json::from_str(
            r#"{ "extra": 1, "agents": { "servers": { "a": { "cwd": "." } } } }"#,
        )
        .unwrap();
        let fields = find(&document);
        let mut written: Value =
            serde_json::from_str(r#"{ "agents": { "servers": { "b": {} } } }"#).unwrap();
        restore(&mut written, &fields);
        assert_eq!(
            written,
            serde_json::json!({ "agents": { "servers": { "b": {} } }, "extra": 1 })
        );
    }
}
