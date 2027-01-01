use std::path::PathBuf;
use std::time::{Duration, Instant};
use zenkai_i18n::t;

use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zenkai_agent::bridge::{Bridge, ENDPOINT_FILE};
use zenkai_agent::settings::{ExternalAgents, PermissionMode, Settings};
use zenkai_agent::tools::{
    self, CallOrigin, NewWorkbook, PlannedWrite, ReadOnlyReason, ReadRequest, ToolCall,
    ToolEndpoint, ToolError, ToolReply, ToolRequest, WorkbookId, WriteRequest,
};

use super::agent_review::AgentWrite;
use super::dialog_button::{ButtonLook, bar_button, ignoring_early_keys};
use super::{Severity, Workspace};
use crate::actions::{AllowAgentChange, DenyAgentChange, ShowAgentChange};
use crate::agent_review::{Written, cells_in, changes_since};
use crate::agent_routing;
use crate::agent_settings::{AgentConfig, BridgeStatus};
use crate::calm::{Calm, Rule};
use crate::chat::approval::AgentChange;
use crate::document::{self, Document};
use crate::sheet_place::SheetPlace;

const APPROVAL_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const APPROVAL_CHECK: Duration = Duration::from_secs(1);
const READ_WAIT_STEP: Duration = Duration::from_millis(20);
const READ_WAIT_STEPS: u32 = 1_500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Decision {
    Allow,
    Deny,
}

pub(super) enum Change {
    Write {
        plan: PlannedWrite,
        // The sheet can move while the change waits, and `plan` keeps where it was.
        place: SheetPlace,
        id: WorkbookId,
        generation: u64,
    },
    Create(NewWorkbook),
}

impl Change {
    fn write(&self) -> Option<(&PlannedWrite, WorkbookId, u64)> {
        match self {
            Change::Write {
                plan,
                id,
                generation,
                ..
            } => Some((plan, *id, *generation)),
            Change::Create(_) => None,
        }
    }
}

pub(super) struct PendingChange {
    call: ToolCall,
    change: Change,
    serial: u64,
    asked_at: Instant,
    focus: FocusHandle,
    return_focus: Option<FocusHandle>,
}

struct PendingText {
    title: String,
    detail: String,
    summary: String,
    consequence: String,
    sample: Option<String>,
    on_screen: bool,
}

pub(super) enum BridgeState {
    Off,
    Starting,
    Running(Bridge),
    // Not retried until the settings change, or a failing start would loop forever.
    Failed(Settings),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BridgeStep {
    Start,
    Stop,
    Forget,
    Stay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SinceFailure {
    Unchanged,
    Changed,
}

fn bridge_step(state: &BridgeState, wanted: ExternalAgents, since: SinceFailure) -> BridgeStep {
    match (state, wanted) {
        (BridgeState::Off, ExternalAgents::Allowed) => BridgeStep::Start,
        (BridgeState::Running(_), ExternalAgents::Blocked) => BridgeStep::Stop,
        (BridgeState::Failed(_), _) if since == SinceFailure::Changed => match wanted {
            ExternalAgents::Allowed => BridgeStep::Start,
            ExternalAgents::Blocked => BridgeStep::Forget,
        },
        _ => BridgeStep::Stay,
    }
}

pub(super) struct AgentLink {
    endpoint: ToolEndpoint,
    bridge: BridgeState,
    pending: Option<PendingChange>,
    next_serial: u64,
}

fn endpoint_file() -> Option<PathBuf> {
    Some(crate::recovery::directory()?.parent()?.join(ENDPOINT_FILE))
}

impl AgentLink {
    pub(super) fn endpoint(&self) -> ToolEndpoint {
        self.endpoint.clone()
    }
}

impl Workspace {
    // Tool calls from every agent arrive here, one at a time, on the UI thread.
    pub(super) fn start_tool_service(window: &mut Window, cx: &mut Context<Self>) -> AgentLink {
        let (endpoint, calls) = tools::channel();
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(call) = calls.recv().await {
                let handled = this.update_in(cx, |this, window, cx| {
                    this.handle_tool_call(call, window, cx)
                });
                if handled.is_err() {
                    break;
                }
            }
        })
        .detach();
        AgentLink {
            endpoint,
            bridge: BridgeState::Off,
            pending: None,
            next_serial: 0,
        }
    }

    pub(super) fn permission(cx: &App) -> PermissionMode {
        cx.global::<AgentConfig>().state.current.agents.permission
    }

    fn handle_tool_call(&mut self, call: ToolCall, window: &mut Window, cx: &mut Context<Self>) {
        if let ToolRequest::GetSelection(id)
        | ToolRequest::Read(id, _)
        | ToolRequest::Write(id, _) = &call.request
        {
            self.documents.touch(*id);
        }
        match call.request.clone() {
            ToolRequest::ListWorkbooks => {
                let listed = agent_routing::summaries(&self.documents, Self::permission(cx));
                call.respond(Ok(ToolReply::Workbooks(listed)));
            }
            ToolRequest::GetSelection(id) => {
                let reply = self.selection_for_agent(id, cx);
                call.respond(reply);
            }
            ToolRequest::Read(id, request) => match agent_routing::target(&self.documents, id) {
                Ok(document) => {
                    let generation = document.generation();
                    self.read_for_agent(call, id, generation, request, cx)
                }
                Err(error) => call.respond(Err(error)),
            },
            ToolRequest::Write(id, request) => match self.plan_agent_write(id, &request, cx) {
                Ok(plan) => self.route_agent_write(call, id, plan, window, cx),
                Err(error) => {
                    let blocked =
                        matches!(error, ToolError::ReadOnly(ReadOnlyReason::ProtectedView));
                    if blocked && call.origin == CallOrigin::Chat {
                        self.tell_chat_editing_is_blocked(cx);
                    }
                    call.respond(Err(error))
                }
            },
            ToolRequest::CreateWorkbook(new) => self.route_agent_create(call, new, window, cx),
            ToolRequest::OpenWorkbook(path) => self.open_for_agent(call, path, window, cx),
        }
    }

    // The workbook on screen has its live selection in the grid; the others keep the one
    // they had when they were put away.
    fn selection_for_agent(&self, id: WorkbookId, cx: &App) -> Result<ToolReply, ToolError> {
        let document = agent_routing::target(&self.documents, id)?;
        let sheet = document
            .sheets
            .iter()
            .find(|info| info.id == document.sheet)
            .map(|info| info.name.clone())
            .ok_or_else(|| ToolError::UnknownSheet(format!("#{}", document.sheet.0 + 1)))?;
        let range = if self.documents.active_id() == Some(id) {
            self.primary_area(cx)
        } else {
            document.view.selection.range()
        };
        Ok(ToolReply::Selection { sheet, range })
    }

    fn read_for_agent(
        &mut self,
        call: ToolCall,
        id: WorkbookId,
        generation: u64,
        request: ReadRequest,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            // Reads wait for queued edits, so an agent reading after its own write sees it.
            let mut shared = None;
            for _ in 0..READ_WAIT_STEPS {
                let state = this.update(cx, |this, _| {
                    this.documents
                        .get(id)
                        .filter(|document| document.is_current(generation))
                        .map(|document| document.begin_read())
                });
                match state {
                    Ok(Some(Some(workbook))) => {
                        shared = Some(workbook);
                        break;
                    }
                    Ok(Some(None)) => cx.background_executor().timer(READ_WAIT_STEP).await,
                    Ok(None) => {
                        call.respond(Err(ToolError::UnknownWorkbook(id)));
                        return;
                    }
                    Err(_) => {
                        call.respond(Err(ToolError::Closed));
                        return;
                    }
                }
            }
            let Some(shared) = shared else {
                call.respond(Err(ToolError::Busy));
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move { tools::read(&request, &document::read_shared(&shared)) })
                .await;
            let saw_hidden = match &result {
                Ok(ToolReply::Cells(page)) => !page.hidden.is_empty(),
                Ok(ToolReply::Found(found)) => !found.hidden.is_empty(),
                _ => false,
            };
            call.respond(result);
            if saw_hidden {
                let notified = this.update(cx, |this, cx| {
                    this.notify(Severity::Warning, t!("notice.agent_read_hidden"), cx)
                });
                if notified.is_err() {
                    tracing::debug!("workspace closed after an agent read");
                }
            }
        })
        .detach();
    }

    fn plan_agent_write(
        &self,
        id: WorkbookId,
        request: &WriteRequest,
        cx: &App,
    ) -> Result<PlannedWrite, ToolError> {
        let document = agent_routing::target(&self.documents, id)?;
        agent_routing::access(document, Self::permission(cx)).check_write()?;
        if self.prompts.blocks_input() || self.goal_seek_previews(id) {
            return Err(ToolError::DialogOpen);
        }
        // An agent write landing under the user's typing would mix the two edits.
        if self.documents.active_id() == Some(id) && self.user_is_editing(cx) {
            return Err(ToolError::UserEditing);
        }
        tools::plan_write(request, &document.sheets)
    }

    fn route_agent_write(
        &mut self,
        call: ToolCall,
        id: WorkbookId,
        plan: PlannedWrite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.documents.get(id) else {
            call.respond(Err(ToolError::UnknownWorkbook(id)));
            return;
        };
        let (place, generation) = (document.place_of(plan.sheet()), document.generation());
        if Self::permission(cx) == PermissionMode::Automatic {
            self.apply_agent_write(call, id, plan, place, window, cx);
            return;
        }
        self.ask_for_approval(
            call,
            Change::Write {
                plan,
                place,
                id,
                generation,
            },
            window,
            cx,
        );
    }

    // One change waits for the user at a time; the bar takes the keyboard when it can.
    pub(super) fn ask_for_approval(
        &mut self,
        call: ToolCall,
        change: Change,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.agent.pending.is_some() {
            call.respond(Err(ToolError::AwaitingApproval));
            return;
        }
        let focus = cx.focus_handle();
        let return_focus = self.take_focus_for_bar(&focus, window, cx);
        let serial = self.agent.next_serial;
        self.agent.next_serial += 1;
        self.agent.pending = Some(PendingChange {
            call,
            change,
            serial,
            asked_at: cx.background_executor().now(),
            focus,
            return_focus,
        });
        self.sync_pending_highlight(cx);
        self.watch_pending_approval(serial, window, cx);
        cx.notify();
    }

    // A client that disconnected or gave up, or a user who never answers, must not leave
    // the approval slot taken: every later write would be refused with nobody to clear it.
    fn watch_pending_approval(&mut self, serial: u64, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(APPROVAL_CHECK).await;
                let finished = this.update_in(cx, |this, window, cx| {
                    let Some(pending) = this.agent.pending.as_ref() else {
                        return true;
                    };
                    if pending.serial != serial {
                        return true;
                    }
                    let now = cx.background_executor().now();
                    let waited = now.saturating_duration_since(pending.asked_at);
                    let timed_out = waited >= APPROVAL_TIMEOUT;
                    if !timed_out && !pending.call.is_abandoned() {
                        return false;
                    }
                    if let Some(pending) = this.agent.pending.take() {
                        if timed_out {
                            pending.call.respond(Err(ToolError::ApprovalTimedOut));
                        }
                        this.release_focus_from_bar(
                            &pending.focus,
                            pending.return_focus.clone(),
                            window,
                            cx,
                        );
                        this.sync_pending_highlight(cx);
                        cx.notify();
                    }
                    true
                });
                if !matches!(finished, Ok(false)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_agent_write(
        &mut self,
        call: ToolCall,
        id: WorkbookId,
        plan: PlannedWrite,
        place: SheetPlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.prompts.blocks_input() || self.goal_seek_previews(id) {
            call.respond(Err(ToolError::DialogOpen));
            return;
        }
        let Some(document) = self.documents.get(id) else {
            call.respond(Err(ToolError::UnknownWorkbook(id)));
            return;
        };
        if document.sheet_at(place).is_none() {
            self.notify(Severity::Warning, t!("notice.edit_sheet_gone"), cx);
            call.respond(Err(ToolError::UnknownSheet(plan.sheet_name().to_string())));
            return;
        }
        let name = document.name();
        let summary = plan.summary();
        let description = plan.describe();
        let write = AgentWrite {
            id,
            generation: self.documents.get(id).map_or(0, Document::generation),
            agent: call
                .client
                .clone()
                .unwrap_or_else(|| t!("approval.external_agent").to_string()),
            description: plan.headline(),
            sheet_name: plan.sheet_name().to_string(),
        };
        let block = plan.input_block();
        let (done, finished) = async_channel::bounded::<Result<Written, String>>(1);
        // An armed painter belongs to the active workbook, so only a write there can move its
        // source.
        if self.documents.active_id() == Some(id) {
            self.disarm_format_painter(crate::format_painter::Input::OtherEdit, cx);
        }
        let accepted = self.edit_document(id, window, cx, move |workbook| {
            let applied = place.now(workbook).and_then(|sheet| {
                let before = block.map(|block| cells_in(workbook, sheet, block));
                plan.on_sheet(sheet).apply(workbook)?;
                let cells =
                    before.map_or_else(Vec::new, |before| changes_since(workbook, sheet, before));
                Ok(Written::now(workbook, sheet, cells))
            });
            let (outcome, applied) = match applied {
                Ok(written) => (Ok(written), Ok(())),
                Err(error) => (Err(error.to_string()), Err(error)),
            };
            if done.try_send(outcome).is_err() {
                tracing::debug!("nobody waits for this agent write any more");
            }
            applied
        });
        if !accepted {
            call.respond(Err(ToolError::ReadOnly(ReadOnlyReason::ValuesOnlyFile)));
            return;
        }
        if self.documents.active_id() == Some(id) {
            self.end_copy_mode(cx);
        }
        self.notify(
            Severity::Info,
            t!("notice.agent_wrote", name = name, description = description),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let reply = match finished.recv().await {
                Ok(Ok(written)) => {
                    let recorded =
                        this.update(cx, |this, cx| this.record_agent_review(write, written, cx));
                    if recorded.is_err() {
                        tracing::debug!("workspace closed before an agent write was recorded");
                    }
                    Ok(ToolReply::Written(summary))
                }
                Ok(Err(message)) => Err(ToolError::Engine(message)),
                Err(_) => Err(ToolError::Closed),
            };
            call.respond(reply);
        })
        .detach();
    }

    pub(super) fn decide_agent_change(
        &mut self,
        decision: Decision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.agent.pending.take() else {
            return;
        };
        self.release_focus_from_bar(&pending.focus, pending.return_focus.clone(), window, cx);
        self.sync_pending_highlight(cx);
        cx.notify();
        match (decision, pending.change) {
            (Decision::Deny, _) => pending.call.respond(Err(ToolError::Declined)),
            (Decision::Allow, Change::Create(new)) => {
                self.create_for_agent(pending.call, new, window, cx)
            }
            (
                Decision::Allow,
                Change::Write {
                    plan,
                    place,
                    id,
                    generation,
                },
            ) => {
                if self.holds_document(id, generation) {
                    self.apply_agent_write(pending.call, id, plan, place, window, cx);
                } else {
                    pending.call.respond(Err(ToolError::UnknownWorkbook(id)));
                }
            }
        }
    }

    fn pending_text(&self, pending: &PendingChange) -> PendingText {
        let who = pending
            .call
            .client
            .clone()
            .unwrap_or_else(|| t!("approval.external_agent").to_string());
        match &pending.change {
            Change::Write {
                plan, place, id, ..
            } => {
                let workbook = self.documents.get(*id).map_or_else(
                    || t!("approval.closed_workbook").to_string(),
                    Document::name,
                );
                PendingText {
                    title: t!("approval.wants_to_change", who = who, workbook = workbook),
                    detail: t!("approval.not_saved", headline = plan.headline()),
                    summary: plan.headline(),
                    consequence: t!("chat.approval.not_saved").to_string(),
                    sample: plan.sample(),
                    on_screen: self.shows_place(*id, *place),
                }
            }
            Change::Create(new) => {
                let title = t!(
                    "approval.wants_to_create",
                    who = who,
                    name = tools::shown_path(&tools::relative_text(&new.path))
                );
                let detail = t!(
                    "approval.create_detail",
                    folder = new.folder.path().display()
                );
                PendingText {
                    summary: title.clone(),
                    consequence: detail.clone(),
                    title,
                    detail,
                    sample: None,
                    on_screen: true,
                }
            }
        }
    }

    fn chat_shows_agent_change(&self, cx: &App) -> bool {
        self.chat.open
            && self
                .chat
                .panel
                .as_ref()
                .is_some_and(|panel| panel.read(cx).shows_agent_change())
    }

    // The bar only shows when the chat does not carry the question itself.
    pub(super) fn sync_chat_change(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.chat.panel.clone() else {
            return;
        };
        let inline = self
            .agent
            .pending
            .as_ref()
            .filter(|pending| pending.call.origin == CallOrigin::Chat);
        let key = inline.map(|pending| (pending.serial, self.pending_text(pending).on_screen));
        if key == self.chat.synced_change {
            return;
        }
        self.chat.synced_change = key;
        let change = inline.map(|pending| {
            let text = self.pending_text(pending);
            AgentChange {
                caption: matches!(pending.change, Change::Write { .. }).then_some(text.title),
                summary: text.summary,
                consequence: text.consequence,
                sample: text.sample,
                offer_show: !text.on_screen,
                asked_at: pending.asked_at,
                focus: pending.focus.clone(),
            }
        });
        // The chat may be mid-update when it leads here, and an entity cannot be updated twice.
        cx.defer(move |cx| panel.update(cx, |panel, cx| panel.set_agent_change(change, cx)));
    }

    pub(super) fn render_agent_approval(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let pending = self.agent.pending.as_ref()?;
        if pending.call.origin == CallOrigin::Chat && self.chat_shows_agent_change(cx) {
            return None;
        }
        let PendingText {
            title,
            detail,
            sample,
            on_screen,
            ..
        } = self.pending_text(pending);
        let calm = Calm::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let show = (!on_screen).then(|| {
            bar_button(
                "agent-show",
                t!("approval.show"),
                ButtonLook::Compact,
                window,
                cx,
                || Box::new(ShowAgentChange),
            )
        });
        let deny = bar_button(
            "agent-deny",
            t!("approval.deny"),
            ButtonLook::CompactPrimaryOnWash,
            window,
            cx,
            || Box::new(DenyAgentChange),
        );
        let allow = bar_button(
            "agent-allow",
            t!("approval.allow"),
            ButtonLook::Compact,
            window,
            cx,
            || Box::new(AllowAgentChange),
        );
        let allow = ignoring_early_keys(allow, pending.asked_at);
        let ring = pending.focus.is_focused(window);
        Some(
            calm.band(v_flex(), Rule::Bottom)
                .key_context("AgentApproval")
                .track_focus(&pending.focus)
                .px_3()
                .py_2()
                .gap_1()
                .when(ring, |strip| strip.shadow(calm.inset_focus()))
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .children(show)
                        .child(deny)
                        .child(allow),
                )
                .child(div().text_sm().text_color(calm.muted_text).child(detail))
                .children(sample.map(|sample| {
                    div()
                        .text_sm()
                        .font_family(mono)
                        .text_color(calm.muted_text)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(sample)
                })),
        )
    }

    fn shows_place(&self, id: WorkbookId, place: SheetPlace) -> bool {
        self.documents.active().is_some_and(|document| {
            document.id == id && document.sheet_at(place) == Some(document.sheet)
        })
    }

    // The amber outline follows the pending change only while its workbook and sheet are on screen.
    pub(super) fn sync_pending_highlight(&mut self, cx: &mut Context<Self>) {
        let range = self
            .agent
            .pending
            .as_ref()
            .and_then(|pending| match &pending.change {
                Change::Write {
                    plan, place, id, ..
                } => self.shows_place(*id, *place).then(|| plan.target()),
                Change::Create(_) => None,
            });
        self.grid.update(cx, |grid, cx| grid.set_pending(range, cx));
        self.sync_chat_change(cx);
    }

    pub(super) fn show_agent_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(PendingChange {
            change: Change::Write {
                plan, place, id, ..
            },
            ..
        }) = self.agent.pending.as_ref()
        else {
            return;
        };
        let (id, place, target) = (*id, *place, plan.target());
        self.show_sheet_beside_chat(cx);
        self.switch_to(id, window, cx);
        if self.documents.active_id() != Some(id) {
            return;
        }
        let sheet = self
            .documents
            .active()
            .and_then(|document| document.sheet_at(place));
        if !sheet.is_some_and(|sheet| self.show_sheet(sheet, window, cx)) {
            return;
        }
        self.grid.update(cx, |grid, cx| {
            grid.show_range(target, cx);
        });
        self.sync_pending_highlight(cx);
    }

    pub(super) fn user_is_editing(&self, cx: &App) -> bool {
        self.formula_bar.is_some()
            || self.grid.read(cx).editor().is_some()
            || self.note_editor.is_some()
    }

    pub(super) fn typing_in_a_field(&self, cx: &App) -> bool {
        self.typing_outside_find(cx) || self.find_bar().is_some()
    }

    pub(super) fn typing_outside_find(&self, cx: &App) -> bool {
        self.user_is_editing(cx)
            || self.rename.is_some()
            || self.go_to.is_some()
            || self.palette.is_some()
            || self.search.is_some()
            || self.generate.is_some()
            || self.sidebar.renaming.is_some()
    }

    // A bar that asks the user something takes the keyboard only when the user is not
    // typing, so a keystroke meant for a field never answers it; the focus it took goes
    // back where it was.
    pub(super) fn take_focus_for_bar(
        &self,
        bar: &FocusHandle,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<FocusHandle> {
        if self.typing_in_a_field(cx) {
            return None;
        }
        let previous = window.focused(cx);
        window.focus(bar, cx);
        previous
    }

    pub(super) fn release_focus_from_bar(
        &self,
        bar: &FocusHandle,
        previous: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if !bar.contains_focused(window, cx) {
            return;
        }
        let target = previous.unwrap_or_else(|| self.grid.focus_handle(cx));
        let target = self
            .shown_pdf_view()
            .and_then(|view| view.read(cx).focus_instead_of(&target, cx))
            .unwrap_or(target);
        window.focus(&target, cx);
    }

    fn holds_document(&self, id: WorkbookId, generation: u64) -> bool {
        self.documents
            .get(id)
            .is_some_and(|document| document.is_current(generation))
    }

    // A change approved after its document closed, was replaced or unloaded would land in
    // another workbook or none. Called after every change to the list of documents.
    pub(super) fn refuse_orphaned_agent_change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let orphaned = self
            .agent
            .pending
            .as_ref()
            .and_then(|pending| pending.change.write())
            .filter(|(_, id, generation)| !self.holds_document(*id, *generation))
            .map(|(_, id, _)| id);
        let Some(orphaned) = orphaned else {
            return;
        };
        if let Some(pending) = self.agent.pending.take() {
            self.release_focus_from_bar(&pending.focus, pending.return_focus.clone(), window, cx);
            pending
                .call
                .respond(Err(ToolError::UnknownWorkbook(orphaned)));
            self.sync_pending_highlight(cx);
            cx.notify();
        }
    }

    pub(super) fn awaiting_approval(&self) -> Option<WorkbookId> {
        self.agent
            .pending
            .as_ref()
            .and_then(|pending| pending.change.write())
            .map(|(_, id, _)| id)
    }

    // Dropping the bridge removes the endpoint file, so no client finds a dead pipe.
    pub(super) fn stop_bridge(&mut self) {
        self.agent.bridge = BridgeState::Off;
    }

    pub(super) fn sync_bridge(&mut self, cx: &mut Context<Self>) {
        let current = cx.global::<AgentConfig>().state.current.clone();
        let since = match &self.agent.bridge {
            BridgeState::Failed(at) if *at == current => SinceFailure::Unchanged,
            _ => SinceFailure::Changed,
        };
        match bridge_step(&self.agent.bridge, current.agents.external_agents, since) {
            BridgeStep::Start => self.start_bridge(cx),
            BridgeStep::Stop => {
                if let BridgeState::Running(bridge) =
                    std::mem::replace(&mut self.agent.bridge, BridgeState::Off)
                {
                    cx.background_executor()
                        .spawn(async move { drop(bridge) })
                        .detach();
                }
                set_bridge_status(BridgeStatus::Off, cx);
            }
            BridgeStep::Forget => {
                self.agent.bridge = BridgeState::Off;
                set_bridge_status(BridgeStatus::Off, cx);
            }
            BridgeStep::Stay => {}
        }
    }

    fn start_bridge(&mut self, cx: &mut Context<Self>) {
        self.agent.bridge = BridgeState::Starting;
        let endpoint = self.agent.endpoint.clone();
        cx.spawn(async move |this, cx| {
            let started = cx
                .background_executor()
                .spawn(
                    async move { Bridge::start(endpoint, endpoint_file().as_deref(), None, None) },
                )
                .await;
            let update = this.update(cx, |this, cx| {
                match started {
                    Ok(bridge) => {
                        this.agent.bridge = BridgeState::Running(bridge);
                        set_bridge_status(BridgeStatus::Listening, cx);
                    }
                    Err(error) => {
                        let settings = cx.global::<AgentConfig>().state.current.clone();
                        this.agent.bridge = BridgeState::Failed(settings);
                        tracing::warn!(%error, "could not start the MCP bridge");
                        set_bridge_status(BridgeStatus::Failed(error.to_string()), cx);
                    }
                }
                this.sync_bridge(cx);
            });
            if update.is_err() {
                tracing::debug!("workspace closed while the MCP bridge started");
            }
        })
        .detach();
    }
}

fn set_bridge_status(status: BridgeStatus, cx: &mut App) {
    cx.update_global::<AgentConfig, _>(|config, _| config.bridge = status);
}

#[cfg(test)]
mod tests {
    use super::{BridgeState, BridgeStep, ExternalAgents, Settings, SinceFailure, bridge_step};

    #[test]
    fn a_failed_bridge_waits_for_a_settings_change_before_starting_again() {
        let failed = BridgeState::Failed(Settings::default());
        let allowed = ExternalAgents::Allowed;
        assert_eq!(
            bridge_step(&failed, allowed, SinceFailure::Unchanged),
            BridgeStep::Stay
        );
        assert_eq!(
            bridge_step(&failed, allowed, SinceFailure::Changed),
            BridgeStep::Start
        );
        assert_eq!(
            bridge_step(&failed, ExternalAgents::Blocked, SinceFailure::Changed),
            BridgeStep::Forget
        );
    }

    #[test]
    fn the_bridge_follows_the_external_agents_setting() {
        let since = SinceFailure::Changed;
        assert_eq!(
            bridge_step(&BridgeState::Off, ExternalAgents::Allowed, since),
            BridgeStep::Start
        );
        assert_eq!(
            bridge_step(&BridgeState::Off, ExternalAgents::Blocked, since),
            BridgeStep::Stay
        );
        assert_eq!(
            bridge_step(&BridgeState::Starting, ExternalAgents::Allowed, since),
            BridgeStep::Stay
        );
    }
}
