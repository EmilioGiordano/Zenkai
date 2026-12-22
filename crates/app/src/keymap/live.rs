use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use gpui_kit::*;
use serde_json::Value;

use super::chord::{Chord, display};
use super::conflict::{self, Claim, Conflict, Scope};
use super::defaults::Binding;
use super::edit::{self, Edit};
use super::model::{Command, Model, is_guarded};
use super::overrides::{Override, Overrides, Problem, validate};
use crate::actions::{FocusNextPane, FocusPreviousPane};
use crate::agent_settings;
use crate::prompt_gate::PROMPT_OPEN_CONTEXT;

const LIST_CONTEXTS: [&str; 3] = ["Palette", "ThemePicker", "SearchOverlay"];

// What settings.json asks for, as last applied to the app's key bindings.
#[derive(Default)]
pub struct KeymapState {
    raw: BTreeMap<String, Value>,
    pub overrides: Overrides,
    pub problems: Vec<Problem>,
    // What the user set for guarded commands in this session; the file alone cannot.
    approved: Overrides,
    pub reset_armed: bool,
}

impl Global for KeymapState {}

pub fn init(cx: &mut App) {
    cx.set_global(KeymapState::default());
    rebuild(cx, &Model::build(), &Overrides::default());
}

// Runs on every change of the settings in force and does work only when the keymap section
// differs from the one already applied.
pub fn sync_with_settings(cx: &mut App) {
    let raw = agent_settings::settings(cx).keymap.clone();
    if cx.global::<KeymapState>().raw == raw {
        return;
    }
    let model = Model::build();
    let approved = cx.global::<KeymapState>().approved.clone();
    let (overrides, problems) = validate(&model, &raw, &foreign_claims(cx, &model), &approved);
    rebuild(cx, &model, &overrides);
    cx.set_global(KeymapState {
        raw,
        overrides,
        problems,
        approved,
        reset_armed: false,
    });
}

// The keymap is rebuilt from what the live one holds that is not ours (cell navigation,
// widget keys, possibly added after startup), plus our own bindings with the overrides.
fn rebuild(cx: &mut App, model: &Model, overrides: &Overrides) {
    let owned = model.owned_names();
    let others: Vec<KeyBinding> = cx
        .key_bindings()
        .borrow()
        .bindings()
        .filter(|binding| !owned.contains(binding.action().name()))
        .filter(|binding| !is_dialog_shield(binding))
        .filter(|binding| !is_prompt_shield(binding))
        .filter(|binding| !is_list_shield(binding))
        .cloned()
        .collect();
    let effective = model.effective(overrides);
    let shields = shield_close_dialog(&effective);
    let prompt_shields = shield_open_prompt(&effective);
    let palette_shields = shield_palette_pane_cycle(&effective);
    let tab_shields = shield_tab_in_lists();
    let ours = effective
        .into_iter()
        .chain(shields)
        .chain(prompt_shields)
        .chain(palette_shields)
        .chain(tab_shields)
        .filter_map(load);
    let rebuilt: Vec<KeyBinding> = others.into_iter().chain(ours).collect();
    cx.clear_key_bindings();
    cx.bind_keys(rebuilt);
}

fn is_dialog_shield(binding: &KeyBinding) -> bool {
    binding.action().as_any().is::<NoAction>()
        && binding
            .predicate()
            .is_some_and(|predicate| mentions(&predicate, "CloseDialog"))
}

// While a close dialog is open no workspace shortcut may act on the document behind it, so
// every workspace chord the dialog does not use itself is switched off inside it.
fn shield_close_dialog(bindings: &[Binding]) -> Vec<Binding> {
    let used: HashSet<&Chord> = bindings
        .iter()
        .filter(|binding| {
            binding
                .context
                .is_some_and(|c| c.starts_with("CloseDialog"))
        })
        .map(|binding| &binding.chord)
        .collect();
    let mut seen: HashSet<&Chord> = HashSet::new();
    bindings
        .iter()
        .filter(|binding| matches!(binding.context, None | Some("Workspace")))
        .filter(|binding| !used.contains(&binding.chord) && seen.insert(&binding.chord))
        .map(|binding| Binding {
            chord: binding.chord.clone(),
            action: Box::new(NoAction),
            context: Some("CloseDialog"),
        })
        .collect()
}

fn is_prompt_shield(binding: &KeyBinding) -> bool {
    binding.action().as_any().is::<NoAction>()
        && binding
            .predicate()
            .is_some_and(|predicate| mentions(&predicate, PROMPT_OPEN_CONTEXT))
}

// A native question is open: nothing in the workspace may act until it is answered.
fn shield_open_prompt(bindings: &[Binding]) -> Vec<Binding> {
    let mut seen: HashSet<&Chord> = HashSet::new();
    bindings
        .iter()
        .filter(|binding| matches!(binding.context, None | Some("Workspace")))
        .filter(|binding| seen.insert(&binding.chord))
        .map(|binding| Binding {
            chord: binding.chord.clone(),
            action: Box::new(NoAction),
            context: Some(PROMPT_OPEN_CONTEXT),
        })
        .collect()
}

fn is_list_shield(binding: &KeyBinding) -> bool {
    binding.action().as_any().is::<NoAction>()
        && binding.predicate().is_some_and(|predicate| {
            LIST_CONTEXTS
                .iter()
                .any(|context| mentions(&predicate, context))
        })
}

// These lists have one control, their search. Tab would reach the window they cover, where
// Escape no longer closes them.
fn shield_tab_in_lists() -> Vec<Binding> {
    let chords: Vec<Chord> = ["tab", "shift-tab"]
        .into_iter()
        .filter_map(|keys| Chord::parse(keys).ok())
        .collect();
    LIST_CONTEXTS
        .into_iter()
        .flat_map(|context| {
            chords.iter().map(move |chord| Binding {
                chord: chord.clone(),
                action: Box::new(NoAction),
                context: Some(context),
            })
        })
        .collect()
}

// The palette leaves the pane keys alone: only a command it runs cycles the panes, from the
// grid, and typing the shortcut inside it does nothing.
fn shield_palette_pane_cycle(bindings: &[Binding]) -> Vec<Binding> {
    bindings
        .iter()
        .filter(|binding| {
            binding.action.as_any().is::<FocusNextPane>()
                || binding.action.as_any().is::<FocusPreviousPane>()
        })
        .map(|binding| Binding {
            chord: binding.chord.clone(),
            action: Box::new(NoAction),
            context: Some("Palette"),
        })
        .collect()
}

fn load(binding: Binding) -> Option<KeyBinding> {
    let predicate = match binding.context.map(KeyBindingContextPredicate::parse) {
        Some(Ok(predicate)) => Some(Rc::new(predicate)),
        Some(Err(error)) => {
            tracing::error!(%error, "a shortcut context does not parse");
            return None;
        }
        None => None,
    };
    match KeyBinding::load(
        binding.chord.as_str(),
        binding.action,
        predicate,
        false,
        None,
        &DummyKeyboardMapper,
    ) {
        Ok(loaded) => Some(loaded),
        Err(error) => {
            tracing::error!(%error, "a shortcut does not load");
            None
        }
    }
}

// Cell navigation applies inside the window whatever the user binds, and widget keys such as
// text editing live deeper still, so only the former and global keys count as taken.
fn foreign_claims(cx: &App, model: &Model) -> Vec<Claim> {
    let owned = model.owned_names();
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    keymap
        .bindings()
        .filter(|binding| !owned.contains(binding.action().name()))
        .filter(|binding| !binding.action().as_any().is::<NoAction>())
        .filter(|binding| {
            binding
                .predicate()
                .is_none_or(|predicate| mentions(&predicate, "Grid"))
        })
        .filter_map(|binding| {
            let [stroke] = binding.keystrokes() else {
                return None;
            };
            Some(Claim {
                chord: Chord::from_keystroke(stroke.inner()).ok()?,
                owner: binding.action().name().to_string(),
                scope: Scope::Both,
                editable: false,
            })
        })
        .collect()
}

// The label with the shortcut the command has right now, for tooltips and buttons.
pub fn labeled(cx: &App, label: &str, action: &dyn Action) -> String {
    match shortcut(cx, action) {
        Some(keys) => format!("{label} ({keys})"),
        None => label.to_string(),
    }
}

pub fn shortcut(cx: &App, action: &dyn Action) -> Option<String> {
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    keymap
        .bindings_for_action(action)
        .next()
        .and_then(|binding| binding.keystrokes().first())
        .map(|stroke| display(stroke.inner()))
}

fn mentions(predicate: &KeyBindingContextPredicate, name: &str) -> bool {
    use KeyBindingContextPredicate::*;
    match predicate {
        Identifier(identifier) => identifier == name,
        Descendant(parent, child) => mentions(parent, name) || mentions(child, name),
        And(left, right) | Or(left, right) => mentions(left, name) || mentions(right, name),
        Equal(..) | NotEqual(..) | Not(_) => false,
    }
}

pub struct Proposal {
    pub command: &'static str,
    pub chord: Chord,
    pub conflict: Option<Conflict>,
}

pub fn propose(cx: &App, model: &Model, command: &Command, chord: Chord) -> Proposal {
    let overrides = &cx.global::<KeymapState>().overrides;
    let claims = model.claims(overrides, &foreign_claims(cx, model));
    Proposal {
        command: command.name,
        conflict: conflict::find(&claims, command.name, &command.scopes(), &chord),
        chord,
    }
}

pub fn commit(cx: &mut App, proposal: &Proposal) {
    let model = Model::build();
    let overrides = &cx.global::<KeymapState>().overrides;
    let mut edits: Vec<Edit> = Vec::new();
    if let Some(Conflict::Replaceable(others)) = &proposal.conflict {
        for name in others {
            let Some(other) = model.command(name) else {
                continue;
            };
            let mut keys = model.keys(other, overrides);
            keys.retain(|chord| *chord != proposal.chord);
            edits.push(Edit::Set {
                command: other.name,
                keys,
            });
        }
    }
    edits.push(Edit::Set {
        command: proposal.command,
        keys: vec![proposal.chord.clone()],
    });
    edit(cx, edits);
}

pub fn remove(cx: &mut App, command: &'static str) {
    edit(
        cx,
        vec![Edit::Set {
            command,
            keys: Vec::new(),
        }],
    );
}

pub fn reset(cx: &mut App, command: &'static str) {
    edit(cx, vec![Edit::Reset { command }]);
}

// The first request arms a confirmation and the second carries it out. Only the entries that
// are in force are removed; what the file holds and was reported as a problem stays.
// Returns whether anything was armed, so the caller can show the Settings window.
pub fn request_reset_all(cx: &mut App) -> bool {
    let state = cx.global::<KeymapState>();
    if state.overrides.len() == 0 {
        return false;
    }
    if state.reset_armed {
        let edits = state
            .overrides
            .iter()
            .map(|(command, _)| Edit::Reset { command })
            .collect();
        edit(cx, edits);
    } else {
        cx.update_global::<KeymapState, _>(|state, _| state.reset_armed = true);
    }
    true
}

pub fn disarm_reset(cx: &mut App) -> bool {
    let armed = cx.global::<KeymapState>().reset_armed;
    if armed {
        cx.update_global::<KeymapState, _>(|state, _| state.reset_armed = false);
    }
    armed
}

fn edit(cx: &mut App, edits: Vec<Edit>) {
    cx.update_global::<KeymapState, _>(|state, _| {
        for edit in &edits {
            match edit {
                Edit::Set { command, keys } if is_guarded(command) => {
                    let replacement = if keys.is_empty() {
                        Override::Removed
                    } else {
                        Override::Keys(keys.clone())
                    };
                    state.approved.insert(command, replacement);
                }
                Edit::Reset { command } => state.approved.remove(command),
                Edit::Set { .. } => {}
            }
        }
        state.reset_armed = false;
    });
    agent_settings::change(cx, move |settings| {
        edit::apply(&Model::build(), &mut settings.keymap, &edits)
    });
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use gpui_kit::{KeyBinding, NoAction};

    use super::{
        Chord, Model, Overrides, PROMPT_OPEN_CONTEXT, is_list_shield, is_prompt_shield, load,
        shield_open_prompt, shield_palette_pane_cycle, shield_tab_in_lists,
    };

    #[test]
    fn every_workspace_chord_is_shielded_while_a_prompt_is_open() {
        let bindings = Model::build().effective(&Overrides::default());
        let shields = shield_open_prompt(&bindings);
        let workspace_chords: HashSet<&Chord> = bindings
            .iter()
            .filter(|binding| matches!(binding.context, None | Some("Workspace")))
            .map(|binding| &binding.chord)
            .collect();
        assert!(!workspace_chords.is_empty());
        assert_eq!(shields.len(), workspace_chords.len());
        for shield in &shields {
            assert_eq!(shield.context, Some(PROMPT_OPEN_CONTEXT));
            assert!(shield.action.as_any().is::<NoAction>());
            assert!(workspace_chords.contains(&shield.chord));
        }
    }

    #[test]
    fn the_pane_keys_are_switched_off_inside_the_palette_wherever_they_are_bound() {
        let bindings = Model::build().effective(&Overrides::default());
        let shields = shield_palette_pane_cycle(&bindings);
        let chords: HashSet<&str> = shields.iter().map(|shield| shield.chord.as_str()).collect();
        assert_eq!(chords, HashSet::from(["f6", "shift-f6"]));
        assert!(shields.iter().all(|shield| {
            shield.context == Some("Palette") && shield.action.as_any().is::<NoAction>()
        }));
        let loaded: Vec<KeyBinding> = shields.into_iter().filter_map(load).collect();
        assert!(loaded.iter().all(is_list_shield));
    }

    #[test]
    fn tab_is_switched_off_in_every_list_and_a_rebuild_does_not_duplicate_it() {
        let shields = shield_tab_in_lists();
        assert_eq!(shields.len(), 6);
        let loaded: Vec<KeyBinding> = shields.into_iter().filter_map(load).collect();
        assert_eq!(loaded.len(), 6);
        assert!(loaded.iter().all(is_list_shield));
    }

    #[test]
    fn a_loaded_prompt_shield_is_recognised_so_a_rebuild_does_not_duplicate_it() {
        let bindings = Model::build().effective(&Overrides::default());
        let loaded: Vec<KeyBinding> = shield_open_prompt(&bindings)
            .into_iter()
            .filter_map(load)
            .collect();
        assert!(!loaded.is_empty());
        assert!(loaded.iter().all(is_prompt_shield));
    }
}
