mod access;
mod access_summary;
mod agent_menu;
pub(crate) mod approval;
mod badge;
mod cards;
mod composer;
mod events;
mod extras;
mod files;
mod folder_sheets;
mod header;
mod launch;
pub(crate) mod mention_candidates;
pub(crate) mod mention_catalog;
mod mention_label;
mod mention_parse;
mod mention_picker;
mod mention_prepare;
mod menus;
mod message_text;
mod model_search;
mod name_guard;
mod permissions;
mod recovery;
pub(crate) mod reference;
mod reference_scan;
mod render;
mod sent_books;
mod session_rows;
mod sessions;
mod slash;
mod startup;
mod tools;
mod transcript;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use gpui_kit::*;
use zenkai_agent::chat::history::{History, RecordId};
use zenkai_agent::chat::session::{CONTEXT_MARKER, PermissionAsk};
use zenkai_agent::chat::state::{AgentState, Select};
use zenkai_agent::chat::thread::{Entry, MessageId, Thread, ToolCallId, TurnState};
use zenkai_agent::settings::{AgentId, PermissionMode};
use zenkai_agent::tools::ToolEndpoint;
use zenkai_types::WorkbookId;

use crate::agent_settings::AgentConfig;
use crate::chat_layout::ChatLayout;
use crate::pane_cycle::Step;
use crate::tab_wrap;
use crate::view::Workspace;
use access::Access;
use launch::{Live, Prepared};
use message_text::MessageText;
use reference::Reference;
use sent_books::SentBooks;
use zenkai_i18n::t;

const SCROLL_FOLLOW_SLACK: f32 = 48.0;
const MAX_NAME_CHARS: usize = 80;
const MAX_PENDING_ASKS: usize = 8;
pub(crate) const MONO: &str = "IBM Plex Mono";

pub enum ChatEvent {
    Leave,
    ViewChanged,
    NeedsAnswer,
    ResumeSession,
    OpenLink(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Chat,
    Sessions,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Start {
    Message,
    WarmUp,
    Switch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Menu {
    Agent,
    Model,
    Access,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Link {
    Idle,
    Preparing,
    Confirming,
    Installing,
    Starting,
    Ready(SharedString),
}

struct Problem {
    text: SharedString,
    login: Option<&'static str>,
}

struct Backup {
    thread: Thread,
    texts: BTreeMap<MessageId, Entity<MessageText>>,
    title: Option<String>,
}

struct Gate {
    prepared: Prepared,
    focus: FocusHandle,
}

pub struct ChatPanel {
    workspace: WeakEntity<Workspace>,
    focus: FocusHandle,
    endpoint: ToolEndpoint,
    composer: Entity<TextareaState>,
    scroll: ScrollHandle,
    thread: Thread,
    texts: BTreeMap<MessageId, Entity<MessageText>>,
    sent_books: SentBooks,
    references: Vec<Reference>,
    link: Link,
    live: Option<Live>,
    queued: Option<(String, Option<String>)>,
    permissions: Vec<PermissionAsk>,
    tools: tools::ToolViews,
    agent_change: Option<approval::AgentChange>,
    change_cells_open: bool,
    editing_blocked: Option<ToolCallId>,
    gate: Option<Gate>,
    problem: Option<Problem>,
    // The prompt of the last turn that failed, so Retry can send it again.
    failed_prompt: Option<String>,
    // The agent session of a conversation whose process was ended, to reload on Restart agent.
    restart_session: Option<String>,
    // Counts Stop presses, so a grace timer only acts on the stop that started it.
    stops: u64,
    turn_started: Option<Instant>,
    // Wall-clock start of the turn, to find the files the agent wrote during it.
    turn_began: Option<SystemTime>,
    state: AgentState,
    history: History,
    history_saves: async_channel::Sender<History>,
    // The agent's id for the live conversation; usage reports are filed under it.
    live_session: Option<String>,
    // The identity of the record the live conversation pushed; the agent's session id
    // is linked to it once reported, so out-of-order starts cannot swap records.
    pending_record: Option<RecordId>,
    // A session of another agent to resume once its switch has completed.
    pending_resume: Option<session_rows::Row>,
    // What the sessions list shows per conversation, computed off the UI thread.
    session_sizes: session_rows::SessionSizes,
    view: View,
    menu: Option<Menu>,
    menu_index: usize,
    // Shown right after a switch so the menu is not empty while the agent restarts.
    remembered_selects: BTreeMap<AgentId, Vec<Select>>,
    pending_agent: Option<agent_menu::PendingAgent>,
    access: Access,
    seen_permission: PermissionMode,
    model_choice: Option<String>,
    effort_choice: Option<String>,
    mode_synced: bool,
    title: Option<String>,
    resume_backup: Option<Backup>,
    sessions_query: Entity<InputState>,
    // Agents filtered out of the sessions list; every agent is on by default.
    hidden_agents: BTreeSet<AgentId>,
    model_query: Entity<InputState>,
    model_scroll: ScrollHandle,
    slash_index: usize,
    // The composer text for which the user closed the slash list.
    slash_dismissed: Option<String>,
    mentions: mention_picker::Mentions,
    // Bumped when a conversation ends, so a late answer from an older session is dropped.
    epoch: u64,
    layout: ChatLayout,
    selected_range: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ChatEvent> for ChatPanel {}

fn closed<E: std::fmt::Display>(result: Result<(), E>) {
    if let Err(error) = result {
        tracing::debug!(%error, "the chat closed before an asynchronous step finished");
    }
}

// The name of a file is the user's, but it still ends up inside text an agent reads.
fn plain_name(name: &str) -> String {
    name.chars()
        .filter(|c| !name_guard::is_unsafe_char(*c) && *c != '"')
        .take(MAX_NAME_CHARS)
        .collect()
}

fn message_with_references(references: &[Reference], typed: &str) -> String {
    if references.is_empty() || typed.trim().is_empty() {
        return typed.to_string();
    }
    let references: Vec<String> = references.iter().map(Reference::text).collect();
    let references = references.join(" ");
    if typed.starts_with('/') {
        format!("{typed} {references}")
    } else {
        format!("{references} {typed}")
    }
}

fn context_line(workbook: Option<(WorkbookId, String)>, selection: Option<&str>) -> String {
    let Some((id, name)) = workbook else {
        return format!(
            "{CONTEXT_MARKER} No workbook is open. New workbooks are made with create_workbook."
        );
    };
    let mut line = format!(
        "{CONTEXT_MARKER} The user is looking at the workbook \"{}\" (workbook id {})",
        plain_name(&name),
        id.0
    );
    if let Some(selection) = selection {
        line.push_str(&format!(", selection {}", plain_name(selection)));
    }
    line.push_str(
        ". Other open workbooks are listed by list_workbooks; address any of them by id.",
    );
    line
}

impl ChatPanel {
    pub fn new(
        workspace: WeakEntity<Workspace>,
        endpoint: ToolEndpoint,
        history_file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ChatPanel {
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .placeholder(t!("chat.composer.placeholder"))
        });
        let sending = cx.subscribe_in(
            &composer,
            window,
            |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => {
                    if this.menu.is_some() {
                        this.menu_accept(cx);
                    } else if this.slash_open(cx) {
                        this.slash_accept(window, cx);
                    } else {
                        this.send(window, cx);
                    }
                }
                InputEvent::Change => {
                    this.slash_index = 0;
                    this.follow_mention_query(cx);
                    cx.notify();
                }
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                InputEvent::PressEnter { .. } => {}
            },
        );
        let settings = cx.observe_global_in::<AgentConfig>(window, |this, window, cx| {
            this.follow_setting(cx);
            this.follow_agent_switch(window, cx);
            cx.notify();
        });
        let sessions_query =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("chat.sessions.search")));
        let searching = cx.subscribe_in(
            &sessions_query,
            window,
            |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    this.menu_index = 0;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } | InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        );
        let model_query =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("chat.model.search")));
        let filtering = cx.subscribe_in(
            &model_query,
            window,
            |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    this.menu_index = 0;
                    this.model_scroll.scroll_to_item(0);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.menu_accept(cx),
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
            },
        );
        let (history_saves, history_queue) = async_channel::unbounded();
        let mut panel = ChatPanel {
            workspace,
            focus: cx.focus_handle(),
            endpoint,
            composer,
            scroll: ScrollHandle::new(),
            thread: Thread::default(),
            texts: BTreeMap::new(),
            sent_books: SentBooks::default(),
            references: Vec::new(),
            link: Link::Idle,
            live: None,
            queued: None,
            permissions: Vec::new(),
            tools: tools::ToolViews::default(),
            agent_change: None,
            change_cells_open: false,
            editing_blocked: None,
            gate: None,
            problem: None,
            failed_prompt: None,
            restart_session: None,
            stops: 0,
            turn_started: None,
            turn_began: None,
            state: AgentState::default(),
            history: History::default(),
            history_saves,
            live_session: None,
            pending_record: None,
            pending_resume: None,
            session_sizes: session_rows::SessionSizes::new(),
            view: View::Chat,
            menu: None,
            menu_index: 0,
            remembered_selects: BTreeMap::new(),
            pending_agent: None,
            access: Access::from_setting(
                cx.global::<AgentConfig>().state.current.agents.permission,
            ),
            seen_permission: cx.global::<AgentConfig>().state.current.agents.permission,
            model_choice: None,
            effort_choice: None,
            mode_synced: false,
            title: None,
            resume_backup: None,
            sessions_query,
            hidden_agents: BTreeSet::new(),
            model_query,
            model_scroll: ScrollHandle::new(),
            slash_index: 0,
            slash_dismissed: None,
            mentions: mention_picker::Mentions::default(),
            epoch: 0,
            layout: ChatLayout::default(),
            selected_range: None,
            _subscriptions: vec![sending, settings, searching, filtering],
        };
        if let Some(path) = history_file {
            panel.load_history(path, history_queue, cx);
        }
        panel
    }

    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    // The sessions list replaces the conversation and the composer, so it is not a stop.
    pub fn composer_shown(&self) -> bool {
        self.view == View::Chat
    }

    // No picker, completion list or launch gate is open over the conversation.
    pub fn at_rest(&self, cx: &App) -> bool {
        self.composer_shown() && self.menu.is_none() && self.gate.is_none() && !self.slash_open(cx)
    }

    pub fn tab_within(&self, step: Step, window: &mut Window, cx: &mut App) {
        tab_wrap::step_within(&self.focus, step, window, cx);
    }

    // Where the keyboard goes when nothing else holds it: the composer, or the search
    // of the sessions list that stands in its place.
    pub fn resting_focus(&self, cx: &App) -> FocusHandle {
        if self.composer_shown() {
            self.composer.focus_handle(cx)
        } else {
            self.sessions_query.focus_handle(cx)
        }
    }

    pub fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        let composer = self.composer.clone();
        composer.update(cx, |state, cx| state.focus(window, cx));
    }

    pub fn add_reference(
        &mut self,
        reference: Reference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.references.contains(&reference) {
            self.references.push(reference);
        }
        self.focus_composer(window, cx);
        cx.notify();
    }

    pub(super) fn remove_reference(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.references.len() {
            self.references.remove(index);
            cx.notify();
        }
    }

    pub(super) fn open_reference(
        &mut self,
        reference: &Reference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        closed(self.workspace.update(cx, |workspace, cx| {
            workspace.reveal_reference(reference, window, cx)
        }));
    }

    pub(super) fn busy(&self) -> bool {
        self.thread.turn() != TurnState::Idle
    }

    pub(super) fn active_workbook(&self, cx: &App) -> Option<(WorkbookId, String)> {
        self.workspace
            .read_with(cx, |workspace, _| workspace.active_workbook_for_chat())
            .ok()
            .flatten()
    }

    fn folder_hint(&self, cx: &App) -> crate::agent_folder::FolderHint {
        self.workspace
            .read_with(cx, |workspace, _| workspace.folder_hint_for_chat())
            .unwrap_or_default()
    }

    pub(super) fn prompt_context(&self, cx: &App) -> Option<String> {
        let selection = self
            .workspace
            .read_with(cx, |workspace, cx| workspace.selection_for_chat(cx))
            .ok()
            .flatten();
        Some(context_line(self.active_workbook(cx), selection.as_deref()))
    }

    pub(super) fn at_bottom(&self) -> bool {
        let remaining = self.scroll.max_offset().y + self.scroll.offset().y;
        remaining.abs() < px(SCROLL_FOLLOW_SLACK)
    }

    pub(super) fn scroll_to_end(&self) {
        self.scroll.scroll_to_bottom();
    }

    pub(crate) fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.composer.read(cx).value().to_string();
        let mentioned = self.prepare_mentions(&typed, cx);
        let text = message_with_references(&self.references, &mentioned.text);
        if !self.thread.submit(text.clone()) {
            return;
        }
        let book = self.active_workbook(cx).map(|(_, name)| name);
        self.sent_books.record(book);
        self.references.clear();
        self.forget_mentions();
        self.composer
            .update(cx, |state, cx| state.set_value("", window, cx));
        let context = self
            .prompt_context(cx)
            .map(|line| mention_picker::with_notes(line, &mentioned.notes));
        self.restart_session = None;
        self.start_turn(text, context, window, cx);
    }

    pub(super) fn start_turn(
        &mut self,
        text: String,
        context: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.failed_prompt = None;
        self.turn_started = Some(Instant::now());
        self.turn_began = Some(SystemTime::now());
        self.problem = None;
        self.set_view(View::Chat, cx);
        self.menu = None;
        self.remember_conversation(&text, cx);
        match &self.live {
            Some(live) if live.ready => live.handle.prompt(text, context),
            _ => {
                self.queued = Some((text, context));
                self.begin(Start::Message, window, cx);
            }
        }
        self.scroll_to_end();
        cx.notify();
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        if !self.busy() {
            return;
        }
        self.thread.request_cancel();
        for ask in self.permissions.drain(..) {
            ask.cancel();
        }
        match &self.live {
            Some(live) if live.ready => {
                live.handle.cancel();
                self.watch_stop(cx);
            }
            _ => {
                self.end_stopped_turn(cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn new_conversation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_conversation(window, cx);
        self.warm_up(window, cx);
    }

    fn reset_conversation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.epoch += 1;
        self.end_session(cx);
        self.forget_mentions();
        for ask in self.permissions.drain(..) {
            ask.cancel();
        }
        self.thread.clear();
        self.tools = tools::ToolViews::default();
        self.editing_blocked = None;
        self.texts.clear();
        self.sent_books.clear();
        self.references.clear();
        self.queued = None;
        self.gate = None;
        self.resume_backup = None;
        self.problem = None;
        self.failed_prompt = None;
        self.restart_session = None;
        self.turn_started = None;
        self.state = AgentState {
            selects: std::mem::take(&mut self.state.selects),
            ..AgentState::default()
        };
        self.mode_synced = false;
        self.set_view(View::Chat, cx);
        self.menu = None;
        self.title = None;
        self.focus_composer(window, cx);
        cx.notify();
    }

    // The user chose this agent, so a launch that needs confirming asks right away.
    pub(super) fn switch_conversation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_conversation(window, cx);
        self.begin(Start::Switch, window, cx);
    }

    pub(super) fn toggle_agent_editing(&mut self, cx: &mut Context<Self>) {
        closed(
            self.workspace
                .update(cx, |workspace, cx| workspace.toggle_agent_editing(cx)),
        );
    }

    fn set_view(&mut self, view: View, cx: &mut Context<Self>) {
        if self.view != view {
            self.view = view;
            cx.emit(ChatEvent::ViewChanged);
        }
    }

    // The refusal arrives for a call that is still running, so it belongs to the latest unfinished
    // card, or else to the latest one.
    pub(crate) fn note_editing_blocked(&mut self, cx: &mut Context<Self>) {
        let cards = self
            .thread
            .entries()
            .iter()
            .rev()
            .filter_map(|entry| match entry {
                Entry::Tool(card) => Some(card),
                _ => None,
            });
        let mut cards = cards.peekable();
        let latest = cards.peek().map(|card| card.id.clone());
        let running = cards
            .find(|card| !card.status.is_finished())
            .map(|card| card.id.clone());
        self.editing_blocked = running.or(latest);
        cx.notify();
    }

    pub(crate) fn clear_editing_blocked(&mut self, cx: &mut Context<Self>) {
        if self.editing_blocked.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn allow_agent_editing(&mut self, cx: &mut Context<Self>) {
        closed(
            self.workspace
                .update(cx, |workspace, cx| workspace.allow_agent_editing(cx)),
        );
    }

    pub(super) fn copy_login_command(&self, cx: &mut Context<Self>) {
        if let Some(command) = self.problem.as_ref().and_then(|problem| problem.login) {
            cx.write_to_clipboard(ClipboardItem::new_string(command.to_string()));
        }
    }
}

#[cfg(test)]
mod tests {
    use zenkai_types::WorkbookId;

    use super::{Reference, context_line, message_with_references, plain_name};

    #[test]
    fn the_context_names_the_workbook_sheet_and_selection() {
        let line = context_line(
            Some((WorkbookId(3), "Ventas.xlsx".to_string())),
            Some("'Cash flow'!A5:B11"),
        );
        assert!(line.starts_with("[Zenkai] "));
        assert!(line.contains("\"Ventas.xlsx\" (workbook id 3)"), "{line}");
        assert!(line.contains("selection 'Cash flow'!A5:B11"), "{line}");
    }

    #[test]
    fn without_a_workbook_the_context_says_so() {
        let line = context_line(None, None);
        assert!(line.contains("No workbook is open"), "{line}");
    }

    #[test]
    fn a_file_name_loses_quotes_and_control_characters_before_an_agent_reads_it() {
        assert_eq!(plain_name("Ventas \"Q3\"\n.xlsx"), "Ventas Q3.xlsx");
    }

    #[test]
    fn a_very_long_file_name_is_cut() {
        assert_eq!(plain_name(&"a".repeat(500)).chars().count(), 80);
    }

    #[test]
    fn plain_name_drops_direction_marks_and_zero_width_characters() {
        let hostile = "a\u{202E}b\u{2066}c\u{200F}d\u{200B}e\u{2028}f\u{FEFF}g\u{061C}h";
        assert_eq!(plain_name(hostile), "abcdefgh");
    }

    #[test]
    fn a_safe_reference_is_sent_unchanged_in_front_of_the_message() {
        let reference = Reference {
            workbook: None,
            sheet: Some("Ventas".to_string()),
            range: zenkai_types::Range::parse_a1("A1:B2").unwrap(),
        };
        assert_eq!(
            message_with_references(std::slice::from_ref(&reference), "sum it"),
            "Ventas!A1:B2 sum it"
        );
        assert_eq!(reference.sheet.as_deref(), Some("Ventas"));
    }
}
