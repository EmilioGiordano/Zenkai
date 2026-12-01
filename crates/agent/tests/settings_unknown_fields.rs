// Spec: a setting this version does not know, written by a newer Zenkai or mistyped by hand,
// never blocks the others and is kept when the file is written again.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;

use proptest::prelude::*;
use serde_json::{Map, Value, json};
use zenkai_agent::preferences::{ColorMode, DarkTheme};
use zenkai_agent::settings::{PermissionMode, Settings, SettingsError, SettingsState};
use zenkai_agent::settings_file::{self, SettingsFileError, SettingsPaths};

const FROM_A_NEWER_VERSION: &str = r#"{
    "$schema": "./settings.schema.json",
    "sync": { "account": "me" },
    "general": { "autosave_seconds": 30, "formula_bar": false, "ribbon": true },
    "appearance": { "mode": "dark", "dark_theme": "nord", "density": "compact" },
    "agents": {
        "permission": "read_only",
        "servers": { "a": { "name": "A", "command": "a", "cwd": "C:/work" } },
        "voice": "on"
    },
    "advanced": { "xlsx_reader": "standard", "gpu": 1 }
}"#;

fn paths_with(dir: &tempfile::TempDir, text: &str) -> SettingsPaths {
    let paths = SettingsPaths {
        folder: dir.path().join("Zenkai"),
    };
    std::fs::create_dir_all(&paths.folder).unwrap();
    std::fs::write(paths.settings(), text).unwrap();
    paths
}

fn file_as_json(paths: &SettingsPaths) -> Value {
    serde_json::from_str(&std::fs::read_to_string(paths.settings()).unwrap()).unwrap()
}

#[test]
fn an_unknown_field_in_every_section_loads_the_known_values_and_names_each_one() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_with(&dir, FROM_A_NEWER_VERSION);
    let settings = settings_file::load(&paths.settings()).unwrap();
    assert_eq!(settings.general.autosave_seconds, 30);
    assert!(!settings.general.formula_bar);
    assert_eq!(settings.appearance.mode, ColorMode::Dark);
    assert_eq!(settings.appearance.dark_theme, DarkTheme::Nord);
    assert_eq!(settings.agents.permission, PermissionMode::ReadOnly);
    assert_eq!(
        settings.unknown_field_names(),
        [
            "sync",
            "general.ribbon",
            "appearance.density",
            "agents.voice",
            "advanced.gpu",
            "agents.servers.a.cwd"
        ]
    );
}

#[test]
fn a_field_the_older_version_does_not_know_is_not_a_problem() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_with(&dir, FROM_A_NEWER_VERSION);
    let mut state = SettingsState::default();
    state.apply_startup(settings_file::load(&paths.settings()), &[]);
    assert_eq!(state.problem, None);
    assert_eq!(state.current.general.autosave_seconds, 30);
    assert_eq!(state.current.unknown_field_names().len(), 6);
}

#[test]
fn a_change_written_from_settings_keeps_every_unknown_field() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_with(&dir, FROM_A_NEWER_VERSION);
    let before = file_as_json(&paths);
    let updated = settings_file::update(&paths, |settings| {
        settings.appearance.dark_theme = DarkTheme::Dracula;
        settings.general.autosave_seconds = 120;
    })
    .unwrap();
    assert_eq!(updated.appearance.dark_theme, DarkTheme::Dracula);
    let after = file_as_json(&paths);
    assert_eq!(after["appearance"]["dark_theme"], json!("dracula"));
    assert_eq!(after["general"]["autosave_seconds"], json!(120));
    assert_eq!(after["sync"], before["sync"]);
    assert_eq!(after["general"]["ribbon"], json!(true));
    assert_eq!(after["appearance"]["density"], json!("compact"));
    assert_eq!(after["agents"]["voice"], json!("on"));
    assert_eq!(after["advanced"]["gpu"], json!(1));
    assert_eq!(after["agents"]["servers"]["a"]["cwd"], json!("C:/work"));
    assert_eq!(settings_file::load(&paths.settings()).unwrap(), updated);
}

#[test]
fn a_typo_loads_as_a_named_warning_and_is_not_dropped() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_with(&dir, r#"{ "agents": { "permision": "read_only" } }"#);
    let loaded = settings_file::load(&paths.settings()).unwrap();
    assert_eq!(loaded.agents.permission, PermissionMode::AskBeforeWrite);
    assert_eq!(loaded.unknown_field_names(), ["agents.permision"]);
    settings_file::update(&paths, |settings| settings.general.formula_bar = false).unwrap();
    assert_eq!(
        file_as_json(&paths)["agents"]["permision"],
        json!("read_only")
    );
}

#[test]
fn a_syntax_error_keeps_the_last_valid_settings_and_does_not_overwrite_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_with(&dir, FROM_A_NEWER_VERSION);
    let mut state = SettingsState::default();
    state.apply_startup(settings_file::load(&paths.settings()), &[]);
    let valid = state.current.clone();

    let broken = FROM_A_NEWER_VERSION.replace("\"gpu\": 1 }", "\"gpu\": }");
    std::fs::write(paths.settings(), &broken).unwrap();
    state.apply_file(settings_file::load(&paths.settings()));
    assert_eq!(state.current, valid);
    assert!(matches!(state.problem, Some(SettingsError::Parse { .. })));

    let refused = settings_file::update(&paths, |settings| settings.general.formula_bar = true);
    assert!(matches!(
        refused,
        Err(SettingsFileError::Settings(SettingsError::Parse { .. }))
    ));
    assert_eq!(std::fs::read_to_string(paths.settings()).unwrap(), broken);
}

#[test]
fn a_value_of_the_wrong_type_is_still_an_error_with_its_position() {
    let error =
        Settings::parse("{\n  \"sync\": 1,\n  \"agents\": { \"permission\": \"sometimes\" }\n}")
            .unwrap_err();
    assert!(matches!(error, SettingsError::Parse { line: 3, .. }));
}

const SECTIONS: [&str; 7] = [
    "",
    "general",
    "appearance",
    "agents",
    "advanced",
    "agents.servers.a",
    "agents.servers.b",
];
const FIRST_SERVER: usize = 5;

fn extra_value() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i32>().prop_map(Value::from),
        "[a-z ]{0,8}".prop_map(Value::from),
        prop::collection::vec(any::<i32>(), 0..4).prop_map(Value::from),
        ("[a-z]{1,4}", any::<bool>()).prop_map(|(key, flag)| {
            let mut object = Map::new();
            object.insert(key, Value::Bool(flag));
            Value::Object(object)
        }),
    ]
}

fn extras() -> impl Strategy<Value = Vec<(usize, String, Value)>> {
    prop::collection::vec(
        (0..SECTIONS.len(), "future_[a-z]{1,6}", extra_value()),
        0..8,
    )
}

fn object_at<'a>(root: &'a mut Map<String, Value>, path: &str) -> &'a mut Map<String, Value> {
    path.split('.').fold(root, |object, segment| {
        object
            .entry(segment)
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .unwrap()
    })
}

fn document(extras: &[(usize, String, Value)]) -> Value {
    let mut root = Map::new();
    for (section, key, value) in extras {
        let target = match section {
            0 => &mut root,
            _ => object_at(&mut root, SECTIONS[*section]),
        };
        if *section >= FIRST_SERVER {
            target.entry("name").or_insert_with(|| Value::from("A"));
            target.entry("command").or_insert_with(|| Value::from("a"));
        }
        target.insert(key.clone(), value.clone());
    }
    Value::Object(root)
}

fn field<'a>(document: &'a Value, section: usize, key: &str) -> Option<&'a Value> {
    match section {
        0 => document.get(key),
        _ => SECTIONS[section]
            .split('.')
            .try_fold(document, |node, segment| node.get(segment))?
            .get(key),
    }
}

fn paths_of(extras: &[(usize, String, Value)]) -> BTreeSet<String> {
    extras
        .iter()
        .map(|(section, key, _)| match section {
            0 => key.clone(),
            _ => format!("{}.{key}", SECTIONS[*section]),
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 500, ..ProptestConfig::default() })]

    #[test]
    fn unknown_fields_survive_load_change_write_and_reload(
        extras in extras(),
        permission in prop::sample::select(PermissionMode::ALL.to_vec()),
        seconds in 10..600u32,
    ) {
        let written = document(&extras);
        let mut settings = Settings::parse(&written.to_string()).unwrap();
        let expected = paths_of(&extras);
        prop_assert_eq!(
            settings.unknown_field_names().into_iter().collect::<BTreeSet<_>>(),
            expected.clone()
        );

        settings.agents.permission = permission;
        settings.general.autosave_seconds = seconds;
        let text = settings.to_json().unwrap();
        let reloaded = Settings::parse(&text).unwrap();

        prop_assert_eq!(reloaded.agents.permission, permission);
        prop_assert_eq!(reloaded.general.autosave_seconds, seconds);
        prop_assert_eq!(
            reloaded.unknown_field_names().into_iter().collect::<BTreeSet<_>>(),
            expected
        );
        let after: Value = serde_json::from_str(&text).unwrap();
        for (section, key, _) in &extras {
            prop_assert_eq!(field(&after, *section, key), field(&written, *section, key));
        }
        prop_assert_eq!(reloaded.to_json().unwrap(), text);
    }
}

#[test]
fn an_unknown_field_is_written_back_at_the_end_of_its_own_section() {
    let settings = Settings::parse(
        r#"{ "sync": 1, "general": { "ribbon": true, "autosave_seconds": 30 },
            "agents": { "voice": "on", "servers": { "a": { "cwd": ".", "name": "A", "command": "a" } } } }"#,
    )
    .unwrap();
    let written: Value = serde_json::from_str(&settings.to_json().unwrap()).unwrap();
    let last_key = |node: &Value| {
        node.as_object()
            .unwrap()
            .keys()
            .next_back()
            .cloned()
            .unwrap()
    };
    assert_eq!(last_key(&written), "sync");
    assert_eq!(last_key(&written["general"]), "ribbon");
    assert_eq!(last_key(&written["agents"]), "voice");
    assert_eq!(last_key(&written["agents"]["servers"]["a"]), "cwd");
    assert_eq!(
        written["general"]["autosave_seconds"],
        json!(30),
        "the known settings stay in place"
    );
}
