use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use gpui_kit::base::text::TextViewState;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AppContext, Context, Entity, FocusHandle, Focusable, ScrollHandle, Subscription, Window, point,
    px,
};
use threadline_core::{github::Reachability, sync::Cancellation};
use threadline_storage::{
    AccountId, Change, Item, ItemId, Store,
    access::{AccessState, RepositoryView},
    queue::{Pane, Projection, QueueRow, Tab, TabView, Workspace},
    reader::{
        BrowseFilter, BrowsePage, BrowseRow, CacheUsage, DiscussionPage, IssueDownload,
        ReaderItemMetadata, ReaderScope, SearchHit, SidebarCounts, TimelinePage,
    },
};

mod activity_view;
mod drafts;
mod history_view;
#[cfg(feature = "e2e")]
pub(crate) mod lifecycle_fixture;
mod media;
mod merge_view;
mod outbox;
#[cfg(feature = "e2e")]
pub(crate) mod performance;
mod pr;
mod pr_view;
mod pull_requests;
mod remote;
mod review_editor;
mod review_threads;
mod review_view;
mod scheduled;
mod sync_bridge;
#[cfg(all(test, feature = "e2e"))]
mod tests;
mod view;
mod write_composer;
pub(crate) use view::bind_shortcuts;

const PAGE: u16 = 40;
const MAX_PANES: usize = 3;
type Outcome<T> = threadline_storage::Result<T>;
type DepartureAction = Box<dyn FnOnce(&mut Window, &mut gpui_kit::App)>;

struct Departure {
    quit: bool,
    after: DepartureAction,
}

pub(crate) struct ReaderAccount {
    pub account: Option<AccountId>,
    pub profile: Option<threadline_storage::access::AccessProfile>,
    pub offline: bool,
    pub reachability: Reachability,
    pub repositories: Vec<RepositoryView>,
}

pub(crate) struct UpdatePolicyChanged(pub bool);
impl gpui_kit::EventEmitter<UpdatePolicyChanged> for ReaderWorkspace {}
pub(crate) struct DepartureRefused(pub &'static str);
impl gpui_kit::EventEmitter<DepartureRefused> for ReaderWorkspace {}

#[cfg(feature = "e2e")]
#[derive(serde::Serialize)]
pub(crate) struct ReaderObservation {
    pub pane_count: usize,
    pub tab_counts: Vec<usize>,
    pub focused_pane: usize,
    pub active_item: Option<i64>,
    pub active_number: Option<u64>,
    pub cached_content_ready: bool,
    pub cached_visible_panes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pane_positions: Option<PanePositionsObservation>,
    pub search_results: Option<usize>,
    pub search_generation: Option<u64>,
    pub first_search_item: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub performance_timing: Option<performance::PaintTiming>,
    pub comments_coverage: Option<String>,
    pub comment_fetch_state: Option<String>,
    pub comment_count: Option<usize>,
    pub timeline_coverage: Option<String>,
    pub download_state: Option<String>,
    pub active_draft_saved: Option<bool>,
    pub active_draft_chars: Option<usize>,
    pub active_draft_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_draft_focus: Option<String>,
    pub signed_out: bool,
    pub offline: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_sync: Option<SyncObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pull_request: Option<pr_view::PrObservation>,
    pub pending_pr_reads: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shared_pr_panes: Vec<pr_view::SharedPrPaneObservation>,
    pub history: Option<history_view::HistoryObservation>,
    pub notification: activity_view::NotificationObservation,
    pub outbox: Option<u64>,
    pub outbox_visible: bool,
    pub outbox_action_state: Option<String>,
    pub outbox_merge_queue_required: bool,
    pub outbox_unattributed_merge_commit: Option<String>,
    pub outbox_action_cancel_requested: bool,
    pub outbox_paused: bool,
    pub active_draft_submitted: Option<bool>,
}

#[cfg(feature = "e2e")]
#[derive(serde::Serialize)]
pub(crate) struct PanePositionsObservation {
    proportions: Vec<f64>,
    panes: Vec<PanePositionObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    layout: Option<PaneLayoutObservation>,
}

#[cfg(feature = "e2e")]
#[derive(serde::Serialize)]
struct PaneLayoutObservation {
    maximized: bool,
    settled: bool,
    strips: Vec<PaneTabStripObservation>,
}

#[cfg(feature = "e2e")]
#[derive(serde::Serialize)]
struct PaneTabStripObservation {
    active: Option<usize>,
    tabs: Vec<PaneTabObservation>,
}

#[cfg(feature = "e2e")]
#[derive(serde::Serialize)]
struct PaneTabObservation {
    id: String,
    item: i64,
    title_sha256: Option<String>,
}

#[cfg(feature = "e2e")]
#[derive(serde::Serialize)]
struct PanePositionObservation {
    index: usize,
    item: i64,
    tab: String,
    repository: i64,
    pull_request: bool,
    discussion_anchor: Option<String>,
    discussion_offset: Option<u32>,
    saved_draft_sha256: Option<String>,
}

#[cfg(feature = "e2e")]
#[derive(serde::Serialize)]
pub(crate) struct SyncObservation {
    panel_open: bool,
    schedule: Option<threadline_storage::sync::WorkSchedule>,
    controls: Option<threadline_storage::sync::SyncControls>,
    cache_generation: u64,
    eligible_outbox: u64,
    connection: String,
    reason: Option<String>,
    pending_reads: Option<u64>,
}

pub(crate) struct ReaderWorkspace {
    store: Arc<Store>,
    runtime: tokio::runtime::Handle,
    service: Option<crate::reader::ReaderService>,
    workspace_visible: bool,
    visible_subscriptions: Option<scheduled::VisibleSubscriptions>,
    sync_worker: Option<Arc<crate::sync_worker::SyncWorker>>,
    sync_update: Option<crate::sync_worker::SyncUpdate>,
    sync_started: bool,
    network: Cancellation,
    network_pending: usize,
    network_started: u64,
    network_observed: u64,
    remote_search: Option<remote::SearchResults>,
    remote_generation: u64,
    remote_error: Option<String>,
    images: HashMap<media::ImageKey, media::ImageState>,
    pr_reads: std::collections::HashSet<pr_view::PrReadKey>,
    merge_views: HashMap<String, merge_view::MergeView>,
    account: Option<AccountId>,
    login: String,
    actor: Option<std::num::NonZeroU64>,
    access: AccessState,
    offline: bool,
    reachability: Reachability,
    checked: Option<i64>,
    contact: Option<i64>,
    repositories: Vec<RepositoryView>,
    scope: ReaderScope,
    back: Vec<ItemId>,
    forward: Vec<ItemId>,
    layout: Workspace,
    layout_busy: bool,
    has_closed_tabs: bool,
    pending_tab_selection: Option<String>,
    surface_focus: FocusHandle,
    inbox_focus: FocusHandle,
    focus: Vec<FocusHandle>,
    focus_events: Vec<Subscription>,
    maximized: bool,
    tab_views: HashMap<String, ItemView>,
    tab_summaries: HashMap<ItemId, BrowseRow>,
    tab_summary_request: u64,
    pending_tabs: HashMap<String, u64>,
    stale_tabs: HashSet<String>,
    tab_generation: u64,
    generation: u64,
    list_generation: u64,
    initial_browse: Option<u64>,
    filter: BrowseFilter,
    saved: Vec<(String, BrowseFilter)>,
    rows: Vec<threadline_storage::reader::BrowseRow>,
    browse_scroll: ScrollHandle,
    browse_needs_refresh: bool,
    next: Option<ItemId>,
    coverage: Option<(threadline_storage::resources::Coverage, Option<i64>)>,
    list_busy: bool,
    search: Entity<InputState>,
    search_hits: Option<Vec<SearchHit>>,
    search_reply: Option<u64>,
    #[cfg(feature = "e2e")]
    performance: performance::ReaderTiming,
    url: Entity<InputState>,
    saved_name: Entity<InputState>,
    author: Entity<InputState>,
    label: Entity<InputState>,
    assignee: Entity<InputState>,
    reviewer: Entity<InputState>,
    dates_after: Entity<InputState>,
    dates_before: Entity<InputState>,
    counts: Option<SidebarCounts>,
    filters_open: bool,
    layout_options_open: bool,
    pull_requests: pull_requests::PullRequestList,
    reading_origin: Surface,
    inbox_detail: Option<(String, threadline_storage::pr::PrSection)>,
    workspace_return: Surface,
    pr_details: HashSet<String>,
    surface: Surface,
    history: history_view::HistoryState,
    activity: activity_view::ActivityState,
    sync_panel: Option<Entity<crate::sync_panel::SyncPanel>>,
    home_summary: Option<(String, Option<String>)>,
    sync_watch: Option<Subscription>,
    #[cfg(feature = "e2e")]
    sync_render_watch: Option<Subscription>,
    cache: Option<CacheUsage>,
    queue: Vec<QueueRow>,
    outbox: outbox::OutboxState,
    drafts: HashMap<String, drafts::Editor>,
    pending_draft: Option<String>,
    review_editors: HashMap<ItemId, review_editor::ReviewEditor>,
    review_pending: HashSet<ItemId>,
    #[cfg(feature = "e2e")]
    pr_change_navigation: u64,
    editor_to_focus: Option<String>,
    departure: Option<Departure>,
    #[cfg(feature = "e2e")]
    observer: Option<crate::observation::Observer>,
    status: Option<&'static str>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Surface {
    Browse,
    Reading,
    PullRequests,
    Activity,
    NotificationSettings,
    Outbox,
    Storage,
    History,
}

struct ItemData {
    item: Option<Item>,
    metadata: Option<ReaderItemMetadata>,
    pr: Option<pr::PullRequestData>,
    anchor_missing: bool,
    discussion: DiscussionPage,
    timeline: TimelinePage,
    linked_items: HashMap<String, ItemId>,
    projections: Vec<Projection>,
    write_choices: Option<threadline_storage::writes::CachedRepositoryChoices>,
    editable_comments: std::collections::HashMap<String, std::num::NonZeroU64>,
    download: Option<IssueDownload>,
}

#[derive(Clone, Copy)]
enum OpenTab {
    CurrentPane,
    Inbox,
    Beside,
    DuplicateBeside,
    Activation,
}

impl ItemData {
    fn read(
        store: &Store,
        account: AccountId,
        actor: Option<std::num::NonZeroU64>,
        tab: &Tab,
        previous_file: Option<(threadline_storage::pr::PrRevision, Arc<pr::SelectedFile>)>,
    ) -> Outcome<Self> {
        let item = tab.item;
        let (discussion, anchor_missing) = match tab
            .view
            .scroll_anchor
            .as_deref()
            .filter(|key| !key.starts_with("thread:") && !key.starts_with(view::REVIEW_URL_ANCHOR))
            .map(|key| key.strip_prefix(view::PR_DISCUSSION_ANCHOR).unwrap_or(key))
        {
            Some(anchor) => match store.discussion_page_at(account, item, anchor, PAGE) {
                Ok(page) => (page, false),
                Err(threadline_storage::Error::NotFound) => {
                    (store.discussion_page(account, item, None, PAGE)?, true)
                }
                Err(error) => return Err(error),
            },
            None => (store.discussion_page(account, item, None, PAGE)?, false),
        };
        let timeline = store.timeline_page(account, item, None, PAGE)?;
        let mut linked_items = HashMap::new();
        for entry in &timeline.entries {
            if let Some(link) = &entry.linked_item
                && let Some(target) = store.resolve_linked_item(account, link)?
            {
                linked_items.insert(entry.remote_key.clone(), target);
            }
        }
        let cached = store.item(account, item)?;
        let pr = if cached
            .as_ref()
            .is_some_and(|item| item.kind == threadline_storage::ItemKind::PullRequest)
        {
            pr::PullRequestData::read(store, account, tab, previous_file)?
        } else {
            None
        };
        let write_choices = if cached
            .as_ref()
            .is_some_and(|item| item.kind == threadline_storage::ItemKind::Issue)
        {
            Some(store.write_choices(
                account,
                cached.as_ref().expect("cached issue").locator.repository,
            )?)
        } else {
            None
        };
        let editable_comments =
            outbox::editable_comments(store, account, item, actor, &discussion)?;
        Ok(ItemData {
            item: cached,
            pr,
            metadata: store.reader_item_metadata(account, item)?,
            anchor_missing,
            discussion,
            timeline,
            linked_items,
            projections: store.projections(account, item)?,
            write_choices,
            editable_comments,
            download: store.issue_download(account, item)?,
        })
    }
}

struct ItemView {
    read_generation: u64,
    data: ItemData,
    pr: Option<Box<pr::PullRequestView>>,
    body: Option<media::CachedMarkdown>,
    notes: Vec<(String, media::CachedMarkdown)>,
    scroll: ScrollHandle,
}

impl ItemView {
    fn use_cached_text(
        data: &mut ItemData,
        mut previous: Option<Self>,
        cx: &mut Context<ReaderWorkspace>,
    ) -> (
        Option<media::CachedMarkdown>,
        Vec<(String, media::CachedMarkdown)>,
    ) {
        let value = data.item.as_ref().map(|item| &item.body);
        let body = if let Some(previous) = previous.as_mut()
            && previous.data.item.as_ref().map(|item| &item.body) == value
        {
            previous.body.take()
        } else {
            match value {
                Some(Change::Value(markdown)) => Some(media::CachedMarkdown::new(markdown, cx)),
                _ => None,
            }
        };
        let notes = if let Some(mut previous) = previous
            && previous.data.discussion.state == data.discussion.state
            && previous.data.discussion.records == data.discussion.records
        {
            std::mem::swap(&mut data.discussion, &mut previous.data.discussion);
            previous.notes
        } else {
            data.discussion
                .records
                .iter()
                .map(|record| {
                    (
                        record.key.clone(),
                        media::CachedMarkdown::new(&record.body, cx),
                    )
                })
                .collect()
        };
        (body, notes)
    }
}

impl ReaderWorkspace {
    #[cfg(feature = "e2e")]
    fn pane_positions(&self, cx: &gpui_kit::App) -> Option<PanePositionsObservation> {
        use sha2::{Digest, Sha256};
        static MODE: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        let mode = MODE
            .get_or_init(|| std::env::var("THREADLINE_E2E_PANE_POSITIONS").ok())
            .as_deref();
        let inspect_layout = mode == Some("layout");
        if !(mode == Some("1") || inspect_layout)
            || self.surface != Surface::Reading
            || self.maximized && !inspect_layout
        {
            return None;
        }
        let panes = self
            .layout
            .panes
            .iter()
            .enumerate()
            .filter_map(|(index, pane)| {
                let tab = pane.tabs.get(pane.active?)?;
                let view = self.tab_views.get(&tab.id)?;
                let item = view.data.item.as_ref()?;
                let saved_draft_sha256 = tab
                    .view
                    .draft
                    .as_ref()
                    .and_then(|id| self.drafts.get(id))
                    .filter(|editor| editor.saved())
                    .map(|editor| {
                        format!(
                            "{:x}",
                            Sha256::digest(editor.view.read(cx).value().as_bytes())
                        )
                    });
                Some(PanePositionObservation {
                    index,
                    item: tab.item.0,
                    tab: tab.id.clone(),
                    repository: item.locator.repository.0,
                    pull_request: item.kind == threadline_storage::ItemKind::PullRequest,
                    discussion_anchor: tab.view.scroll_anchor.clone(),
                    discussion_offset: (view.scroll.bounds().size.height > px(0.))
                        .then(|| (-view.scroll.offset().y.as_f32()).max(0.) as u32),
                    saved_draft_sha256,
                })
            })
            .collect();
        Some(PanePositionsObservation {
            proportions: self.layout.proportions.clone(),
            panes,
            layout: inspect_layout.then(|| PaneLayoutObservation {
                maximized: self.maximized,
                settled: !self.layout_busy,
                strips: self
                    .layout
                    .panes
                    .iter()
                    .map(|pane| PaneTabStripObservation {
                        active: pane.active,
                        tabs: pane
                            .tabs
                            .iter()
                            .map(|tab| PaneTabObservation {
                                id: tab.id.clone(),
                                item: tab.item.0,
                                title_sha256: self
                                    .tab_summaries
                                    .get(&tab.item)
                                    .and_then(|summary| summary.title.as_ref())
                                    .map(|title| format!("{:x}", Sha256::digest(title.as_bytes()))),
                            })
                            .collect(),
                    })
                    .collect(),
            }),
        })
    }

    #[cfg(feature = "e2e")]
    fn cached_active_panes(&self) -> usize {
        self.layout
            .panes
            .iter()
            .filter(|pane| {
                pane.active
                    .and_then(|index| pane.tabs.get(index))
                    .and_then(|tab| self.tab_views.get(&tab.id))
                    .is_some_and(|view| view.data.item.is_some())
            })
            .count()
    }

    #[cfg(feature = "e2e")]
    pub(crate) fn observation(
        &self,
        synchronization_open: bool,
        window: &Window,
        cx: &gpui_kit::App,
    ) -> ReaderObservation {
        use sha2::{Digest, Sha256};
        let active = self
            .layout
            .panes
            .get(self.layout.focused_pane)
            .and_then(|pane| pane.active.and_then(|index| pane.tabs.get(index)));
        let draft = active
            .and_then(|tab| tab.view.draft.as_ref())
            .and_then(|id| self.drafts.get(id));
        let cached = active.and_then(|tab| self.tab_views.get(&tab.id));
        ReaderObservation {
            pane_count: self.layout.panes.len(),
            tab_counts: self
                .layout
                .panes
                .iter()
                .map(|pane| pane.tabs.len())
                .collect(),
            focused_pane: self.layout.focused_pane,
            active_item: active.map(|tab| tab.item.0),
            active_number: cached
                .and_then(|view| view.data.item.as_ref())
                .map(|item| item.locator.number),
            cached_content_ready: active
                .and_then(|tab| self.tab_views.get(&tab.id))
                .is_some_and(|view| view.data.item.is_some()),
            cached_visible_panes: self.cached_active_panes(),
            pane_positions: self.pane_positions(cx),
            search_results: self.search_hits.as_ref().map(Vec::len),
            search_generation: self.search_reply,
            performance_timing: self.performance.ready(
                active.map(|tab| tab.item.0),
                cached.is_some_and(|view| view.data.item.is_some()),
                self.search_reply,
            ),
            first_search_item: self
                .search_hits
                .as_ref()
                .and_then(|hits| hits.first())
                .map(|hit| hit.row.item.0),
            comments_coverage: cached
                .map(|view| format!("{:?}", view.data.discussion.state.coverage)),
            comment_fetch_state: cached
                .map(|view| format!("{:?}", view.data.discussion.state.fetch)),
            comment_count: cached.map(|view| view.notes.len()),
            timeline_coverage: cached
                .map(|view| format!("{:?}", view.data.timeline.state.coverage)),
            download_state: cached
                .and_then(|view| view.data.download.as_ref())
                .map(|download| format!("{:?}", download.state)),
            active_draft_saved: draft.map(drafts::Editor::saved),
            active_draft_chars: draft.map(|draft| draft.view.read(cx).value().chars().count()),
            active_draft_sha256: draft.map(|draft| {
                let value = draft.view.read(cx).value();
                format!("{:x}", Sha256::digest(value.as_bytes()))
            }),
            active_draft_focus: draft
                .filter(|draft| {
                    active.is_some_and(|tab| tab.id == draft.tab_id && tab.item == draft.item)
                        && draft.view.focus_handle(cx).is_focused(window)
                })
                .map(|_| format!("reader-draft-input-{}", self.layout.focused_pane)),
            signed_out: self.access == AccessState::SignedOut,
            offline: self.offline,
            shared_sync: self.sync_update.as_ref().map(|update| {
                let settings = self
                    .sync_panel
                    .as_ref()
                    .and_then(|panel| panel.read(cx).saved_settings());
                SyncObservation {
                    panel_open: synchronization_open,
                    schedule: settings.map(|settings| settings.schedule.clone()),
                    controls: settings.map(|settings| settings.controls),
                    cache_generation: update.cache_generation,
                    eligible_outbox: update.eligible_outbox,
                    connection: format!("{:?}", update.connection.status),
                    reason: update.connection.reason.map(|reason| format!("{reason:?}")),
                    pending_reads: update.status.as_ref().map(|status| status.pending),
                }
            }),
            pull_request: active.and_then(|tab| self.pr_observation(tab, cx)),
            pending_pr_reads: self.pr_reads.len(),
            shared_pr_panes: self.shared_pr_observation(cx),
            history: (self.surface == Surface::History).then(|| self.history.observation()),
            notification: self.notification_observation(),
            outbox: self.counts.map(|counts| counts.outbox),
            outbox_visible: self.surface == Surface::Outbox,
            outbox_action_state: self.outbox.selected_state(),
            outbox_merge_queue_required: self.outbox.selected_merge_queue_required(),
            outbox_unattributed_merge_commit: self.outbox.unattributed_merge_commit(),
            outbox_action_cancel_requested: self.outbox.cancel_requested(),
            outbox_paused: self.outbox.is_paused(),
            active_draft_submitted: draft.map(|draft| draft.current_submission().is_some()),
        }
    }
    pub(crate) fn new(
        store: Arc<Store>,
        runtime: tokio::runtime::Handle,
        service: Option<crate::reader::ReaderService>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut field = |label| cx.new(|cx| InputState::new(window, cx).placeholder(label));
        let [
            search,
            url,
            saved_name,
            author,
            label,
            assignee,
            reviewer,
            dates_after,
            dates_before,
        ] = [
            field("Search downloaded content"),
            field("https://github.com/owner/repo/issues/123"),
            field("Saved view name"),
            field("Author"),
            field("Label"),
            field("Assignee"),
            field("Reviewer"),
            field("Updated after (YYYY-MM-DD)"),
            field("Updated before (YYYY-MM-DD)"),
        ];
        let mut reader = Self {
            store,
            runtime,
            service,
            workspace_visible: true,
            visible_subscriptions: None,
            sync_worker: None,
            sync_update: None,
            sync_started: false,
            network: Cancellation::new(),
            network_pending: 0,
            network_started: 0,
            network_observed: 0,
            remote_search: None,
            remote_generation: 0,
            remote_error: None,
            images: HashMap::new(),
            pr_reads: std::collections::HashSet::new(),
            merge_views: HashMap::new(),
            account: None,
            login: String::new(),
            actor: None,
            access: AccessState::Unchecked,
            offline: false,
            reachability: Reachability::NotAttempted,
            checked: None,
            contact: None,
            repositories: Vec::new(),
            scope: ReaderScope::Selected,
            back: Vec::new(),
            forward: Vec::new(),
            layout: empty_workspace(),
            layout_busy: false,
            has_closed_tabs: false,
            pending_tab_selection: None,
            surface_focus: cx.focus_handle(),
            inbox_focus: cx.focus_handle(),
            focus: Vec::new(),
            focus_events: Vec::new(),
            maximized: false,
            tab_views: HashMap::new(),
            tab_summaries: HashMap::new(),
            tab_summary_request: 0,
            pending_tabs: HashMap::new(),
            stale_tabs: HashSet::new(),
            tab_generation: 0,
            generation: 0,
            list_generation: 0,
            initial_browse: None,
            filter: BrowseFilter::default(),
            saved: Vec::new(),
            rows: Vec::new(),
            browse_scroll: ScrollHandle::new(),
            browse_needs_refresh: false,
            next: None,
            coverage: None,
            list_busy: false,
            search,
            search_hits: None,
            search_reply: None,
            #[cfg(feature = "e2e")]
            performance: performance::ReaderTiming::new(),
            url,
            saved_name,
            author,
            label,
            assignee,
            reviewer,
            dates_after,
            dates_before,
            counts: None,
            filters_open: false,
            layout_options_open: false,
            pull_requests: Default::default(),
            reading_origin: Surface::PullRequests,
            inbox_detail: None,
            workspace_return: Surface::PullRequests,
            pr_details: HashSet::new(),
            surface: Surface::PullRequests,
            history: history_view::HistoryState::default(),
            activity: activity_view::ActivityState::default(),
            sync_panel: None,
            home_summary: None,
            sync_watch: None,
            #[cfg(feature = "e2e")]
            sync_render_watch: None,
            cache: None,
            queue: Vec::new(),
            outbox: outbox::OutboxState::default(),
            drafts: HashMap::new(),
            pending_draft: None,
            review_editors: HashMap::new(),
            review_pending: HashSet::new(),
            #[cfg(feature = "e2e")]
            pr_change_navigation: 0,
            editor_to_focus: None,
            departure: None,
            #[cfg(feature = "e2e")]
            observer: None,
            status: None,
        };
        reader.ensure_focus_handles(MAX_PANES, window, cx);
        reader
            .focus_events
            .push(cx.observe_window_bounds(window, Self::refresh_visible_tab_cache));
        reader
            .focus_events
            .push(
                cx.observe_global::<crate::display_time::DisplayClock>(|reader, cx| {
                    if let Some(worker) = &reader.sync_worker {
                        worker.wake(None);
                    }
                    cx.notify();
                }),
            );
        reader.focus_events.push(
            cx.observe_global_in::<crate::activity_delivery::ActivityInbox>(
                window,
                |reader, window, cx| reader.drain_notification_inbox(window, cx),
            ),
        );
        reader.focus_events.push(cx.subscribe_in(
            &reader.search,
            window,
            |reader, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    reader.local_search(window, cx);
                }
            },
        ));
        reader.focus_events.push(cx.subscribe_in(
            &reader.url,
            window,
            |reader, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    reader.open_url(window, cx);
                }
            },
        ));
        reader
    }

    fn ensure_focus_handles(&mut self, count: usize, window: &mut Window, cx: &mut Context<Self>) {
        while self.focus.len() < count {
            let pane = self.focus.len();
            let focus = cx.focus_handle();
            self.focus_events
                .push(cx.on_focus_in(&focus, window, move |this, window, cx| {
                    this.remember_pane_focus(pane, window, cx);
                }));
            self.focus.push(focus);
        }
    }

    fn remember_pane_focus(&mut self, pane: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout_busy || self.layout.focused_pane == pane || pane >= self.layout.panes.len() {
            return;
        }
        self.capture_scroll(cx);
        let mut layout = self.layout.clone();
        layout.focused_pane = pane;
        self.save_layout(layout, window, cx);
    }

    pub(crate) fn has_account(&self) -> bool {
        self.account.is_some()
    }

    /// The monitoring summary and latest refresh result shown in the status bar.
    pub(crate) fn set_home_summary(&mut self, summary: Option<(String, Option<String>)>) {
        self.home_summary = summary;
    }

    pub(crate) fn refresh_home(
        &mut self,
        account: AccountId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.account != Some(account) || self.offline {
            return;
        }
        self.launch(
            window,
            cx,
            move |store| store.refresh_monitored_reads(account, now_ms()),
            |this, result, window, cx| {
                match result {
                    Ok(Some(_)) => {
                        if let Some(worker) = &this.sync_worker {
                            worker.wake(None);
                        }
                    }
                    Ok(None) => {}
                    Err(_) => {
                        this.status = Some("Could not schedule a refresh of monitored items.");
                    }
                }
                if this.surface == Surface::Browse {
                    this.browse(false, window, cx);
                } else if this.surface == Surface::PullRequests {
                    this.refresh_pull_requests(window, cx);
                }
                this.refresh_sidebar_counts(window, cx);
                this.refresh_tab_summaries(window, cx);
            },
        );
    }

    pub(crate) fn focus_active(&self, window: &mut Window) {
        let focus = if self.surface == Surface::Reading {
            self.focus
                .get(self.layout.focused_pane)
                .unwrap_or(&self.surface_focus)
        } else if self.surface == Surface::PullRequests {
            &self.inbox_focus
        } else {
            &self.surface_focus
        }
        .clone();
        window.on_next_frame(move |window, cx| focus.focus(window, cx));
    }

    fn show_reading(&mut self, window: &mut Window) {
        if self.surface != Surface::Reading {
            self.reading_origin = self.surface;
            self.surface = Surface::Reading;
            self.layout_options_open = false;
            self.focus_active(window);
        }
    }

    fn displayed_tab<'a>(&self, tab: &'a Tab) -> std::borrow::Cow<'a, Tab> {
        if let Some((id, section)) = &self.inbox_detail
            && id == &tab.id
            && *section != Self::saved_pr_section(tab)
        {
            let mut display = tab.clone();
            display
                .view
                .pr_reader
                .get_or_insert_with(Default::default)
                .section = *section;
            return std::borrow::Cow::Owned(display);
        }
        std::borrow::Cow::Borrowed(tab)
    }

    fn saved_pr_section(tab: &Tab) -> threadline_storage::pr::PrSection {
        tab.view
            .pr_reader
            .as_ref()
            .map_or_else(Default::default, |settings| settings.section)
    }

    fn end_inbox_detail(&mut self) {
        if let Some((id, section)) = self.inbox_detail.take()
            && self
                .layout
                .panes
                .iter()
                .flat_map(|pane| &pane.tabs)
                .find(|tab| tab.id == id)
                .is_some_and(|tab| Self::saved_pr_section(tab) != section)
        {
            self.tab_views.remove(&id);
            self.pending_tabs.remove(&id);
        }
    }

    fn resume_reading(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_reading(window);
        if self.active_tab().is_none()
            && let Some(index) = self
                .layout
                .panes
                .iter()
                .position(|pane| pane.active.is_some())
        {
            self.remember_pane_focus(index, window, cx);
        }
        self.load_visible(window, cx);
        self.restore_active_draft(window, cx);
        self.focus_active(window);
        cx.notify();
    }

    fn leave_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = self.workspace_return;
        self.show_destination(self.reading_origin, window, cx);
        self.workspace_return = workspace;
    }

    fn remember_workspace(&mut self) {
        if matches!(
            self.surface,
            Surface::Reading | Surface::Browse | Surface::PullRequests
        ) {
            self.workspace_return = self.surface;
        }
    }

    fn show_destination(
        &mut self,
        destination: Surface,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match destination {
            Surface::Browse => {
                if self.browse_needs_refresh {
                    if self.search_hits.is_some() {
                        self.local_search(window, cx);
                    } else {
                        self.browse(false, window, cx);
                    }
                } else {
                    self.surface = Surface::Browse;
                    cx.notify();
                }
                self.surface_focus.focus(window, cx);
            }
            Surface::Activity | Surface::NotificationSettings => {
                self.show_activity(destination == Surface::NotificationSettings, window, cx)
            }
            Surface::History => self.show_history(window, cx),
            Surface::Outbox => self.show_outbox(false, window, cx),
            Surface::Storage => self.show_cache(window, cx),
            Surface::Reading if self.active_tab().is_some() => {
                let origin = self.reading_origin;
                self.resume_reading(window, cx);
                self.reading_origin = origin;
            }
            Surface::PullRequests | Surface::Reading => self.show_pull_requests(window, cx),
        }
    }

    pub(crate) fn set_account(
        &mut self,
        state: ReaderAccount,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ReaderAccount {
            account,
            profile,
            offline,
            reachability,
            repositories,
        } = state;
        let profile = profile.as_ref();
        let changed = self.account != account;
        let offline_changed = self.offline != offline;
        let previous_access = self.access;
        if offline && !self.offline {
            self.network.cancel();
            self.network = Cancellation::new();
            self.network_pending = 0;
        }
        let scope_changed = !self
            .repositories
            .iter()
            .map(|repo| (repo.id, repo.selected))
            .eq(repositories.iter().map(|repo| (repo.id, repo.selected)));
        self.offline = offline;
        self.access = profile.map_or(AccessState::Unchecked, |item| item.access);
        self.actor = profile.map(|profile| profile.user_id);
        self.login = profile.map_or_else(String::new, |item| item.login.clone());
        let checked = profile.and_then(|item| item.checked_at_ms);
        if changed || (reachability != Reachability::NotAttempted && checked >= self.checked) {
            self.reachability = reachability;
            self.checked = checked;
            if reachability == Reachability::ReceivedResponse {
                self.contact = checked.or(self.contact);
            }
        }
        if changed {
            self.network.cancel();
            self.network = Cancellation::new();
            self.network_pending = 0;
            self.sync_update = None;
            self.remote_search = None;
            self.remote_error = None;
            self.images.clear();
            self.pr_reads.clear();
            self.merge_views.clear();
            self.release_drafts();
            self.review_editors.clear();
            self.review_pending.clear();
            self.account = account;
            self.generation += 1;
            self.contact = if reachability == Reachability::ReceivedResponse {
                checked
            } else {
                None
            };
            self.layout = empty_workspace();
            self.maximized = false;
            self.filter = BrowseFilter::default();
            self.surface = Surface::PullRequests;
            self.pull_requests = Default::default();
            self.reading_origin = Surface::PullRequests;
            self.inbox_detail = None;
            self.workspace_return = Surface::PullRequests;
            self.pr_details.clear();
            self.has_closed_tabs = false;
            self.layout_options_open = false;
            self.history = history_view::HistoryState::default();
            self.activity = activity_view::ActivityState::default();
            self.sync_panel = None;
            self.sync_watch = None;
            #[cfg(feature = "e2e")]
            {
                self.sync_render_watch = None;
            }
            self.rows.clear();
            self.browse_scroll = ScrollHandle::new();
            self.browse_needs_refresh = false;
            self.next = None;
            self.saved.clear();
            self.list_busy = false;
            self.queue.clear();
            self.outbox = outbox::OutboxState::default();
            self.tab_views.clear();
            self.tab_summaries.clear();
            self.pending_tabs.clear();
            self.stale_tabs.clear();
            self.pending_tab_selection = None;
            self.search_hits = None;
            self.search_reply = None;
            self.pending_draft = None;
            self.editor_to_focus = None;
            self.counts = None;
            self.coverage = None;
            self.cache = None;
            self.status = None;
            self.scope = ReaderScope::Selected;
            self.back.clear();
            self.forward.clear();
            self.layout_busy = account.is_some();
            self.initial_browse = account.map(|_| self.list_generation);
        }
        self.repositories = repositories;
        if !changed && scope_changed {
            self.pull_requests.selection_changed();
            if let ReaderScope::Repository(id) = self.scope
                && !self
                    .repositories
                    .iter()
                    .any(|repo| repo.id == id && repo.selected)
            {
                self.scope = ReaderScope::Selected;
            }
            self.browse_needs_refresh = true;
            self.list_generation += 1;
            self.list_busy = false;
            self.rows.clear();
            self.next = None;
            self.coverage = None;
            self.counts = None;
            self.browse_scroll = ScrollHandle::new();
            if let Some(hits) = self.search_hits.as_mut() {
                hits.clear();
            }
            self.remote_generation += 1;
            self.remote_search = None;
        }
        if changed {
            self.adopt_sync_snapshot(window, cx);
        }
        if let Some(worker) = self.sync_worker.as_ref() {
            if changed || offline_changed {
                worker.interrupt(None);
            } else if scope_changed || self.access != previous_access {
                worker.wake(None);
            }
        }
        if let Some(account) = account {
            if !changed
                && (scope_changed || self.access != previous_access)
                && self.surface == Surface::Outbox
            {
                self.refresh_outbox_state(window, cx);
            }
            if changed {
                #[cfg(feature = "e2e")]
                if let Some(observer) = self.observer.as_ref() {
                    observer.mark_startup(crate::observation::StartupStage::AccountLoaded);
                }
                self.launch(
                    window,
                    cx,
                    move |store| {
                        let Some((layout, maximized)) = store.reader_layout(account)? else {
                            return Ok(None);
                        };
                        let summaries = store.tab_summaries(account, &open_items(&layout))?;
                        Ok(Some((
                            layout,
                            maximized,
                            summaries,
                            store.has_closed_tabs(account)?,
                        )))
                    },
                    move |this, result, window, cx| {
                        this.layout_busy = false;
                        match result {
                            Ok(Some((mut layout, maximized, summaries, has_closed_tabs))) => {
                                this.has_closed_tabs = has_closed_tabs;
                                this.ensure_focus_handles(layout.panes.len(), window, cx);
                                layout.record_focused_tab_activation();
                                this.layout = layout;
                                this.tab_summaries = summaries;
                                this.maximized = maximized.is_some();
                                #[cfg(feature = "e2e")]
                                if let Some(observer) = this.observer.as_ref() {
                                    observer.mark_startup(
                                        crate::observation::StartupStage::LayoutLoaded,
                                    );
                                }
                            }
                            Ok(None) => {}
                            Err(_) => {
                                this.status = Some("The saved workspace could not be loaded.")
                            }
                        }
                        if this.initial_browse.take().is_some()
                            && this.surface == Surface::PullRequests
                        {
                            this.show_pull_requests(window, cx);
                        }
                        if this.surface != Surface::Browse {
                            let selection = this.pull_requests.selection;
                            this.launch(
                                window,
                                cx,
                                move |store| {
                                    Ok((
                                        store.reader_views(account)?,
                                        store.sidebar_counts(account, ReaderScope::Selected)?,
                                    ))
                                },
                                move |this, result, _, _| {
                                    if let Ok((views, counts)) = result {
                                        this.saved = views;
                                        if this.scope == ReaderScope::Selected
                                            && this.pull_requests.selection == selection
                                        {
                                            this.counts = Some(counts);
                                        }
                                    }
                                },
                            );
                        }
                        if this.surface == Surface::Reading {
                            this.load_visible(window, cx);
                        }
                        this.maybe_start_sync();
                        this.restore_active_draft(window, cx);
                        this.focus_active(window);
                        this.drain_notification_inbox(window, cx);
                        this.settle_departure(window, cx);
                    },
                );
            }
            if !changed && scope_changed && self.initial_browse.is_none() {
                if self.surface != Surface::Browse || self.search_hits.is_some() {
                    self.refresh_sidebar_counts(window, cx);
                }
                if self.surface == Surface::PullRequests {
                    self.refresh_pull_requests(window, cx);
                } else if self.surface == Surface::Browse {
                    self.show_destination(Surface::Browse, window, cx);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn departing(&self) -> bool {
        self.departure.is_some()
    }

    pub(crate) fn request_departure(
        &mut self,
        quit: bool,
        after: impl FnOnce(&mut Window, &mut gpui_kit::App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .departure
            .as_ref()
            .is_some_and(|departure| departure.quit || !quit)
        {
            return;
        }
        self.capture_drafts(cx);
        self.capture_review_editors(cx);
        self.departure = Some(Departure {
            quit,
            after: Box::new(after),
        });
        self.capture_history_scroll(window, cx);
        self.settle_departure(window, cx);
    }

    fn settle_departure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.departure.is_none()
            || self.layout_busy
            || self.pending_draft.is_some()
            || !self.review_pending.is_empty()
            || self.merge_views.values().any(|merge| merge.busy)
            || self.history.busy
            || self.activity.busy
        {
            return;
        }
        if self.drafts.values().any(|editor| editor.failed)
            || self.review_editors.values().any(|editor| editor.failed)
        {
            self.departure.take();
            let message = "A draft could not be saved. Your text is still in its editor.";
            self.status = Some(message);
            cx.emit(DepartureRefused(message));
            cx.notify();
            return;
        }
        if self
            .drafts
            .values()
            .any(|editor| !editor.saved() || editor.submitting)
            || self
                .review_editors
                .values()
                .any(|editor| !editor.saved() || editor.sending)
        {
            self.status = Some("Saving drafts before leaving the workspace…");
            cx.notify();
            return;
        }
        let Some(account) = self.account else { return };
        self.capture_scroll(cx);
        let layout = self.layout.clone();
        let maximized = self.maximized.then_some(layout.focused_pane);
        self.layout_busy = true;
        self.launch(
            window,
            cx,
            move |store| store.save_reader_layout(account, &layout, maximized),
            |this, result, window, cx| {
                this.layout_busy = false;
                if result.is_err() {
                    this.departure.take();
                    let message = "Workspace state could not be saved. Your tabs remain open.";
                    this.status = Some(message);
                    cx.emit(DepartureRefused(message));
                    return;
                }
                this.capture_drafts(cx);
                this.capture_review_editors(cx);
                if this.drafts.values().any(|editor| !editor.saved())
                    || this
                        .review_editors
                        .values()
                        .any(|editor| !editor.saved() || editor.sending)
                {
                    this.settle_departure(window, cx);
                    return;
                }
                let Some(Departure { quit, after }) = this.departure.take() else {
                    return;
                };
                this.status = None;
                if quit {
                    this.finish_saved_departure(window, cx, after);
                } else {
                    window.defer(cx, after);
                }
            },
        );
    }

    pub(crate) fn finish_saved_departure(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        after: impl FnOnce(&mut Window, &mut gpui_kit::App) + 'static,
    ) {
        let mut handles = self.stop_editors();
        handles.extend(self.close_review_editors());
        let visibility = self
            .visible_subscriptions
            .take()
            .map(scheduled::VisibleSubscriptions::finish);
        cx.spawn_in(window, async move |_, cx| {
            for handle in handles {
                let _ = handle.await;
            }
            if let Some(visibility) = visibility {
                let _ = visibility.await;
            }
            let _ = cx.update(after);
        })
        .detach();
    }

    fn launch<R, F, H>(&self, window: &Window, cx: &mut Context<Self>, operation: F, handle: H)
    where
        R: Send + 'static,
        F: FnOnce(&Store) -> Outcome<R> + Send + 'static,
        H: FnOnce(&mut Self, Outcome<R>, &mut Window, &mut Context<Self>) + 'static,
    {
        let store = Arc::clone(&self.store);
        let epoch = self.generation;
        let work = self.runtime.spawn_blocking(move || operation(&store));
        cx.spawn_in(window, async move |view, cx| {
            let result = work
                .await
                .unwrap_or(Err(threadline_storage::Error::Conflict(
                    "local operation interrupted",
                )));
            let _ = view.update_in(cx, move |this, window, cx| {
                if epoch == this.generation {
                    handle(this, result, window, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn browse(&mut self, more: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account else { return };
        if more && (self.next.is_none() || self.list_busy) {
            return;
        }
        self.initial_browse = None;
        let after = more.then_some(self.next).flatten();
        self.browse_needs_refresh = false;
        self.surface = Surface::Browse;
        let scope = self.scope;
        let filter = self.filter.clone();
        self.list_generation += 1;
        let generation = self.list_generation;
        self.list_busy = true;
        self.search_hits = None;
        self.search_reply = None;
        self.launch(
            window,
            cx,
            move |store| {
                Ok((
                    store.browse_page(account, scope, &filter, after, PAGE)?,
                    store.sidebar_counts(account, scope)?,
                    store.reader_views(account)?,
                ))
            },
            move |this, result, _, _| {
                if generation != this.list_generation {
                    return;
                }
                this.list_busy = false;
                match result {
                    Ok((
                        BrowsePage {
                            items,
                            next,
                            coverage,
                            last_validated_at_ms,
                        },
                        counts,
                        saved,
                    )) => {
                        if !more {
                            this.rows.clear();
                        }
                        this.rows.extend(items);
                        this.next = next;
                        this.coverage = Some((coverage, last_validated_at_ms));
                        this.counts = Some(counts);
                        this.saved = saved;
                    }
                    Err(_) => {
                        this.status = Some("This view could not be read from the local cache.")
                    }
                }
            },
        );
        cx.notify();
    }

    fn local_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account else { return };
        self.browse_needs_refresh = false;
        let phrase = self.search.read(cx).value().to_string();
        if phrase.trim().is_empty() {
            self.browse(false, window, cx);
            return;
        }
        self.surface = Surface::Browse;
        self.list_generation += 1;
        let generation = self.list_generation;
        self.list_busy = true;
        self.search_hits = Some(Vec::new());
        self.search_reply = None;
        #[cfg(feature = "e2e")]
        self.performance
            .start(performance::Action::Search(generation));
        let scope = self.scope;
        self.launch(
            window,
            cx,
            move |store| store.search_downloaded(account, scope, &phrase, PAGE),
            move |this, result, _, _| {
                if generation != this.list_generation {
                    return;
                }
                this.list_busy = false;
                match result {
                    Ok(hits) => {
                        this.search_hits = Some(hits);
                        this.search_reply = Some(generation);
                    }
                    Err(_) => this.status = Some("The downloaded-content search could not finish."),
                }
            },
        );
        cx.notify();
    }

    fn show_outbox(&mut self, more: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account else { return };
        if self.surface != Surface::Outbox {
            self.surface = Surface::Outbox;
            self.surface_focus.focus(window, cx);
        }
        self.refresh_outbox_state(window, cx);
        self.outbox.queue_generation += 1;
        let generation = self.outbox.queue_generation;
        let after = if more {
            self.queue.last().map_or(0, |row| row.sequence)
        } else {
            0
        };
        self.launch(
            window,
            cx,
            move |store| store.queue_page(account, after, PAGE),
            move |this, result, _, _| {
                if this.outbox.queue_generation != generation {
                    return;
                }
                match result {
                    Ok(rows) => {
                        if !more {
                            this.queue.clear();
                        }
                        this.queue.extend(rows);
                    }
                    Err(_) => this.status = Some("The local Outbox could not be read."),
                }
            },
        );
        cx.notify();
    }

    fn show_cache(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account else { return };
        self.surface = Surface::Storage;
        self.surface_focus.focus(window, cx);
        self.launch(
            window,
            cx,
            move |store| store.cache_usage(account),
            |this, result, _, _| {
                this.cache = result.ok();
            },
        );
        cx.notify();
    }

    pub(crate) fn sync_settings_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<crate::sync_panel::SyncPanel>> {
        let account = self.account?;
        if let Some(panel) = &self.sync_panel {
            panel.update(cx, |panel, cx| panel.refresh(window, cx));
        } else {
            let store = Arc::clone(&self.store);
            let runtime = self.runtime.clone();
            let panel =
                cx.new(|cx| crate::sync_panel::SyncPanel::new(store, runtime, account, window, cx));
            #[cfg(feature = "e2e")]
            if let Some(observer) = self.observer.as_ref() {
                panel.update(cx, |panel, _| panel.set_observer(Some(observer.clone())));
                self.sync_render_watch = Some(cx.observe(&panel, |_, _, cx| cx.notify()));
            }
            self.sync_watch = Some(cx.subscribe_in(
                &panel,
                window,
                |this, _, change: &crate::sync_panel::SettingsChanged, window, cx| {
                    let offline = change.current.work_offline;
                    cx.emit(UpdatePolicyChanged(
                        !offline && !change.current.pause_background,
                    ));
                    let offline_changed = change.previous.work_offline != offline;
                    if offline && !this.offline {
                        this.network.cancel();
                        this.network = Cancellation::new();
                    }
                    this.offline = offline;
                    if let Some(worker) = this.sync_worker.as_ref() {
                        if offline_changed {
                            worker.interrupt((!offline).then_some(
                                threadline_core::connectivity::ProbeTrigger::NetworkChanged,
                            ));
                        } else if !change.previous.pause_background
                            && change.current.pause_background
                        {
                            worker.interrupt(None);
                        } else {
                            worker.wake(None);
                        }
                    }
                    window.dispatch_action(Box::new(crate::workspace::ReloadLocalAccount), cx);
                    cx.notify();
                },
            ));
            self.sync_panel = Some(panel);
        }
        self.sync_panel.clone()
    }

    fn refresh_tab_summaries(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account else { return };
        self.tab_summary_request += 1;
        let request = self.tab_summary_request;
        let items = open_items(&self.layout);
        if items.is_empty() {
            self.tab_summaries.clear();
            return;
        }
        self.launch(
            window,
            cx,
            move |store| store.tab_summaries(account, &items),
            move |this, result, _, _| {
                if request == this.tab_summary_request
                    && let Ok(summaries) = result
                {
                    this.tab_summaries = summaries;
                }
            },
        );
    }

    fn load_visible(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open: HashSet<_> = self
            .layout
            .panes
            .iter()
            .flat_map(|pane| pane.tabs.iter().map(|tab| tab.item))
            .collect();
        self.tab_summaries.retain(|item, _| open.contains(item));
        if open
            .iter()
            .any(|item| !self.tab_summaries.contains_key(item))
        {
            self.refresh_tab_summaries(window, cx);
        }
        self.refresh_visible_tab_cache(window, cx);
    }

    fn focused_pane_only(&self, window: &Window) -> bool {
        self.inbox_detail.is_some()
            || self.maximized
            || window.viewport_size().width.as_f32() < 260. + 390. * self.layout.panes.len() as f32
    }

    pub(crate) fn refresh_visible_tab_cache(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.workspace_visible || self.surface != Surface::Reading {
            return;
        }
        let focused_only = self.focused_pane_only(window);
        let tabs: Vec<_> = self
            .layout
            .panes
            .iter()
            .enumerate()
            .filter(|(index, _)| !focused_only || *index == self.layout.focused_pane)
            .filter_map(|(_, pane)| pane.active.and_then(|index| pane.tabs.get(index)))
            .filter(|tab| {
                self.inbox_detail
                    .as_ref()
                    .is_none_or(|(id, _)| *id == tab.id)
            })
            .filter(|tab| {
                self.stale_tabs.contains(&tab.id)
                    || !self.tab_views.contains_key(&tab.id)
                        && !self.pending_tabs.contains_key(&tab.id)
            })
            .cloned()
            .collect();
        for tab in tabs {
            self.load_tab(tab, window, cx);
        }
    }

    fn prepare_tab_read(&mut self, tab: &Tab) -> u64 {
        self.stale_tabs.remove(&tab.id);
        self.tab_generation += 1;
        self.pending_tabs
            .insert(tab.id.clone(), self.tab_generation);
        self.tab_generation
    }

    fn load_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account else { return };
        let actor = self.actor;
        let request = self.prepare_tab_read(&tab);
        let source = self.displayed_tab(&tab).into_owned();
        let previous_file = self.current_pr(&tab.id).and_then(|pr| {
            Some((
                pr.data.revision.clone(),
                pr.data.files.as_ref()?.selected.clone()?,
            ))
        });
        self.launch(
            window,
            cx,
            move |store| ItemData::read(store, account, actor, &source, previous_file),
            move |this, result, window, cx| this.apply_tab_read(&tab, request, result, window, cx),
        );
    }

    fn apply_tab_read(
        &mut self,
        requested: &Tab,
        request: u64,
        result: Outcome<ItemData>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = requested.id.clone();
        let item = requested.item;
        if self.pending_tabs.get(&id) != Some(&request) {
            #[cfg(all(test, feature = "e2e"))]
            tests::diff_preparation::record_discarded_read(&id);
            return;
        }
        self.pending_tabs.remove(&id);
        let Some(tab) = self
            .layout
            .panes
            .iter()
            .flat_map(|pane| &pane.tabs)
            .find(|tab| tab.id == id && tab.item == item)
            .cloned()
        else {
            return;
        };
        let tab = self.displayed_tab(&tab).into_owned();
        match result {
            Ok(mut data) => {
                if let Some(item) = &data.item
                    && let Some(summary) = self.tab_summaries.get(&item.id)
                {
                    let title = match &item.title {
                        Change::Value(title) => Some(title.as_str()),
                        _ => None,
                    };
                    if summary.title.as_deref() != title
                        || summary.repository != item.locator.repository
                        || summary.number != item.locator.number
                        || summary.kind != item.kind
                    {
                        self.refresh_tab_summaries(window, cx);
                    }
                }
                let mut old = self.tab_views.remove(&id);
                let scroll = old
                    .as_ref()
                    .map_or_else(ScrollHandle::new, |view| view.scroll.clone());
                if old.is_none() && tab.view.scroll_offset > 0 {
                    let handle = scroll.clone();
                    window.on_next_frame(move |_, _| {
                        handle.set_offset(point(px(0.), px(-(tab.view.scroll_offset as f32))))
                    });
                } else if old.is_none() && tab.view.scroll_anchor.is_some() && !data.anchor_missing
                {
                    let discussion = 5
                        + usize::from(data.metadata.is_some())
                        + usize::from(data.discussion.state.error.is_some());
                    scroll.scroll_to_item(discussion);
                }
                if let Some(set) = data.pr.as_ref().and_then(|pr| pr.references.as_ref()) {
                    for current in self
                        .layout
                        .panes
                        .iter_mut()
                        .flat_map(|pane| &mut pane.tabs)
                        .filter(|tab| tab.item == item)
                    {
                        if let Some(context) = current.view.context.as_mut() {
                            pr::refresh_context(set, context);
                        }
                    }
                }
                let prior = old.as_mut().and_then(|view| view.pr.take().map(|pr| *pr));
                let pr = data
                    .pr
                    .take()
                    .map(|data| Box::new(pr::PullRequestView::new(data, &tab, prior, window, cx)));
                let (body, notes) = ItemView::use_cached_text(&mut data, old, cx);
                self.tab_views.insert(
                    id,
                    ItemView {
                        read_generation: request,
                        data,
                        pr,
                        body,
                        notes,
                        scroll,
                    },
                );
                self.trim_inactive_views(cx);
                self.restore_review(tab, window, cx);
                #[cfg(feature = "e2e")]
                if let Some(observer) = self.observer.as_ref()
                    && self.layout.panes.len() == 2
                    && self.cached_active_panes() == 2
                {
                    observer.mark_startup(crate::observation::StartupStage::ActivePanesHydrated);
                }
            }
            Err(_) => self.status = Some("The cached item could not be loaded."),
        }
        self.maybe_start_sync();
    }

    fn capture_scroll(&mut self, cx: &gpui_kit::App) {
        for tab in self.layout.panes.iter_mut().flat_map(|pane| &mut pane.tabs) {
            if self.inbox_detail.as_ref().is_some_and(|(id, section)| {
                id == &tab.id && *section != Self::saved_pr_section(tab)
            }) {
                continue;
            }
            if let Some(view) = self.tab_views.get(&tab.id) {
                tab.view.scroll_offset = (-view.scroll.offset().y.as_f32()).max(0.) as u64;
                if let Some(pr_view) = view.pr.as_ref() {
                    let settings = tab.view.pr_reader.get_or_insert_with(Default::default);
                    if pr_view.context_scroll.bounds().size.height > px(0.) {
                        settings.context_scroll =
                            (-pr_view.context_scroll.offset().y.as_f32()).max(0.) as u32;
                    }
                    if pr_view.issue_scroll.bounds().size.height > px(0.) {
                        settings.issue_scroll =
                            (-pr_view.issue_scroll.offset().y.as_f32()).max(0.) as u32;
                    }
                    if settings.section == threadline_storage::pr::PrSection::Files
                        && pr_view.data.revision.pr == tab.item
                        && let Some(anchor) =
                            pr_view.visible_code_anchor(settings.selected_path.as_deref(), cx)
                    {
                        settings.code_viewport_anchor = Some(anchor);
                    }
                }
            }
        }
    }

    fn save_layout(&mut self, layout: Workspace, window: &mut Window, cx: &mut Context<Self>) {
        self.save_layout_with_tab(layout, None, false, None, window, cx);
    }

    fn save_layout_with_tab(
        &mut self,
        mut layout: Workspace,
        target: Option<Tab>,
        show_cached: bool,
        recent: Option<ItemId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = self.account else { return };
        if self.layout_busy {
            return;
        }
        if self.inbox_detail.as_ref().is_some_and(|(id, _)| {
            layout
                .panes
                .get(layout.focused_pane)
                .and_then(|pane| pane.active.and_then(|index| pane.tabs.get(index)))
                .is_none_or(|tab| tab.id != *id)
        }) {
            self.end_inbox_detail();
        }
        self.layout_busy = true;
        layout.record_focused_tab_activation();
        let remaining: HashSet<_> = layout
            .panes
            .iter()
            .flat_map(|pane| pane.tabs.iter().map(|tab| tab.id.as_str()))
            .collect();
        let closing_positions: Vec<_> = self
            .layout
            .panes
            .iter()
            .flat_map(|pane| &pane.tabs)
            .filter(|tab| !remaining.contains(tab.id.as_str()))
            .cloned()
            .collect();
        let state = layout.clone();
        let closed = !closing_positions.is_empty();
        let maximized = self.maximized.then_some(layout.focused_pane);
        let optimistic = show_cached
            && target.as_ref().is_some_and(|tab| {
                !self.pending_tabs.contains_key(&tab.id)
                    && self
                        .tab_views
                        .get(&tab.id)
                        .is_some_and(|view| view.data.item.is_some())
            });
        let previous = optimistic.then(|| std::mem::replace(&mut self.layout, layout.clone()));
        let preload = target
            .filter(|tab| {
                !self.tab_views.contains_key(&tab.id) && !self.pending_tabs.contains_key(&tab.id)
            })
            .map(|tab| {
                let request = self.prepare_tab_read(&tab);
                (tab, request)
            });
        let pending = preload
            .as_ref()
            .map(|(tab, request)| (tab.id.clone(), *request));
        let actor = self.actor;
        self.launch(
            window,
            cx,
            move |store| {
                store.save_reader_layout_with_closing_positions(
                    account,
                    &state,
                    maximized,
                    &closing_positions,
                )?;
                Ok(preload.map(|(tab, request)| {
                    let result = ItemData::read(store, account, actor, &tab, None);
                    (tab, request, result)
                }))
            },
            move |this, result, window, cx| {
                this.layout_busy = false;
                let editor_to_focus = this.editor_to_focus.take();
                match result {
                    Ok(preloaded) => {
                        this.has_closed_tabs |= closed;
                        let reloading = layout
                            .panes
                            .iter()
                            .filter_map(|pane| pane.active.and_then(|index| pane.tabs.get(index)))
                            .filter(|tab| {
                                let previous = previous
                                    .as_ref()
                                    .unwrap_or(&this.layout)
                                    .panes
                                    .iter()
                                    .flat_map(|pane| &pane.tabs)
                                    .find(|old| old.id == tab.id);
                                previous.is_some_and(|old| {
                                    let old_pr = pr::tab_settings(old);
                                    let new_pr = pr::tab_settings(tab);
                                    old_pr.section != new_pr.section
                                        || old_pr.selected_path != new_pr.selected_path
                                        || old.view.context != tab.view.context
                                })
                            })
                            .cloned()
                            .collect::<Vec<_>>();
                        this.layout = layout;
                        this.pr_details.retain(|id| {
                            this.layout
                                .panes
                                .iter()
                                .any(|pane| pane.tabs.iter().any(|tab| tab.id == *id))
                        });
                        if this.surface == Surface::Reading
                            && this.layout.panes.iter().all(|pane| pane.tabs.is_empty())
                        {
                            this.leave_reader(window, cx);
                        }
                        this.tab_views.retain(|id, _| {
                            this.layout
                                .panes
                                .iter()
                                .any(|pane| pane.tabs.iter().any(|tab| tab.id == *id))
                        });
                        this.merge_views.retain(|id, _| {
                            this.layout
                                .panes
                                .iter()
                                .any(|pane| pane.tabs.iter().any(|tab| tab.id == *id))
                        });
                        this.drafts.retain(|_, editor| {
                            this.layout
                                .panes
                                .iter()
                                .any(|pane| pane.tabs.iter().any(|tab| tab.id == editor.tab_id))
                        });
                        this.review_editors.retain(|_, editor| {
                            this.layout
                                .panes
                                .iter()
                                .any(|pane| pane.tabs.iter().any(|tab| tab.id == editor.tab_id))
                        });
                        this.stale_tabs
                            .extend(reloading.into_iter().map(|tab| tab.id));
                        this.load_visible(window, cx);
                        if let Some((tab, request, result)) = preloaded {
                            this.apply_tab_read(&tab, request, result, window, cx);
                        }
                        if let Some(item) = recent {
                            if this.surface == Surface::Reading {
                                this.focus_active(window);
                            }
                            let store = Arc::clone(&this.store);
                            this.runtime.spawn_blocking(move || {
                                store.record_recent_item(account, item, now_ms())
                            });
                        }
                        this.restore_active_draft(window, cx);
                        this.finish_notification_item(window, cx);
                        if let Some(editor) = editor_to_focus.and_then(|id| this.drafts.get(&id)) {
                            let focus = editor.view.focus_handle(cx);
                            window.on_next_frame(move |window, cx| focus.focus(window, cx));
                        }
                    }
                    Err(_) => {
                        if let Some(previous) = previous {
                            this.layout = previous;
                            this.focus_active(window);
                        }
                        if let Some((tab, request)) = pending
                            && this.pending_tabs.get(&tab) == Some(&request)
                        {
                            this.pending_tabs.remove(&tab);
                        }
                        if recent.is_some() && this.inbox_detail.is_some() {
                            this.show_pull_requests(window, cx);
                        }
                        this.status =
                            Some("Workspace changes could not be saved. Your tabs are still open.")
                    }
                }
                this.apply_pending_tab_selection(window, cx);
                this.settle_departure(window, cx);
            },
        );
        cx.notify();
    }

    fn open(
        &mut self,
        item: ItemId,
        anchor: Option<String>,
        mode: OpenTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.layout_busy {
            return;
        }
        let current = self.active_tab().map(|tab| tab.item);
        self.capture_scroll(cx);
        self.end_inbox_detail();
        let mut layout = self.layout.clone();
        let activation = matches!(mode, OpenTab::Activation | OpenTab::Inbox)
            .then(|| layout.activation_tab(item))
            .flatten();
        let index = if let Some((pane, _)) = activation {
            pane
        } else if matches!(mode, OpenTab::Beside | OpenTab::DuplicateBeside) {
            if layout.panes.len() == 1 {
                layout.panes.push(Pane {
                    active: None,
                    tabs: Vec::new(),
                });
                layout.proportions = vec![0.5; 2];
            }
            (layout.focused_pane + 1) % layout.panes.len()
        } else {
            layout.focused_pane
        };
        let pane = &mut layout.panes[index];
        let existing = if matches!(mode, OpenTab::DuplicateBeside) {
            None
        } else {
            activation
                .map(|(_, tab)| tab)
                .or_else(|| pane.matching_tab(item))
        };
        let tab = if let Some(existing) = existing {
            pane.active = Some(existing);
            &mut pane.tabs[existing]
        } else {
            let mut view = TabView::default();
            if matches!(mode, OpenTab::Inbox) {
                view.pr_reader = Some(threadline_storage::pr::PrTabView {
                    section: threadline_storage::pr::PrSection::Conversation,
                    ..Default::default()
                });
            }
            pane.tabs.push(Tab {
                id: view_id(),
                item,
                view,
            });
            pane.active = Some(pane.tabs.len() - 1);
            pane.tabs.last_mut().expect("just added a tab")
        };
        let preserve_view = anchor.is_none();
        if let Some(anchor) = anchor {
            if [
                "thread:",
                view::REVIEW_URL_ANCHOR,
                view::PR_DISCUSSION_ANCHOR,
            ]
            .into_iter()
            .any(|prefix| anchor.starts_with(prefix))
            {
                tab.view
                    .pr_reader
                    .get_or_insert_with(Default::default)
                    .section = threadline_storage::pr::PrSection::Conversation;
            }
            tab.view.scroll_anchor = Some(anchor);
            tab.view.scroll_offset = 0;
            self.tab_views.remove(&tab.id);
        }
        if matches!(mode, OpenTab::Inbox) {
            let section = threadline_storage::pr::PrSection::Conversation;
            if Self::saved_pr_section(tab) != section {
                self.tab_views.remove(&tab.id);
                self.pending_tabs.remove(&tab.id);
            }
            self.inbox_detail = Some((tab.id.clone(), section));
        }
        let target = self.displayed_tab(tab).into_owned();
        layout.focused_pane = index;
        self.show_reading(window);
        if let Some(previous) = current.filter(|previous| *previous != item) {
            push_history(&mut self.back, previous);
            self.forward.clear();
        }
        self.save_layout_with_tab(
            layout,
            Some(target),
            existing.is_some() && preserve_view,
            Some(item),
            window,
            cx,
        );
    }

    fn active_tab(&self) -> Option<&Tab> {
        let pane = self.layout.panes.get(self.layout.focused_pane)?;
        pane.tabs.get(pane.active?)
    }

    fn navigate_history(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout_busy {
            return;
        }
        let Some(current) = self.active_tab().map(|tab| tab.item) else {
            return;
        };
        let (source, target) = if forward {
            (&mut self.forward, &mut self.back)
        } else {
            (&mut self.back, &mut self.forward)
        };
        let Some(item) = source.pop() else { return };
        push_history(target, current);
        self.capture_scroll(cx);
        let mut layout = self.layout.clone();
        let pane = &mut layout.panes[layout.focused_pane];
        let index = pane.matching_tab(item).unwrap_or_else(|| {
            pane.tabs.push(Tab {
                id: view_id(),
                item,
                view: TabView::default(),
            });
            pane.tabs.len() - 1
        });
        pane.active = Some(index);
        self.show_reading(window);
        self.save_layout(layout, window, cx);
    }

    fn reopen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account else { return };
        if self.layout_busy {
            return;
        }
        self.layout_busy = true;
        self.launch(
            window,
            cx,
            move |store| {
                let reopened = store.reopen_last_tab(account, None)?.is_some();
                Ok((
                    store.workspace(account)?,
                    reopened,
                    store.has_closed_tabs(account)?,
                ))
            },
            |this, result, window, cx| {
                this.layout_busy = false;
                if let Ok((Some(layout), reopened, has_closed_tabs)) = result {
                    this.has_closed_tabs = has_closed_tabs;
                    this.layout = layout;
                    if reopened {
                        this.show_reading(window);
                    }
                    this.load_visible(window, cx);
                    this.restore_active_draft(window, cx);
                }
                this.apply_pending_tab_selection(window, cx);
                this.settle_departure(window, cx);
            },
        );
    }
}

fn open_items(layout: &Workspace) -> Vec<ItemId> {
    layout
        .panes
        .iter()
        .flat_map(|pane| pane.tabs.iter().map(|tab| tab.item))
        .collect()
}

fn empty_workspace() -> Workspace {
    Workspace {
        focused_pane: 0,
        proportions: vec![1.],
        panes: vec![Pane {
            active: None,
            tabs: Vec::new(),
        }],
    }
}

fn push_history(history: &mut Vec<ItemId>, item: ItemId) {
    if history.last() == Some(&item) {
        return;
    }
    if history.len() >= 100 {
        history.remove(0);
    }
    history.push(item);
}

fn view_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "view-{}-{}-{}",
        std::process::id(),
        now_ms(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|value| i64::try_from(value.as_millis()).ok())
        .unwrap_or_default()
}
