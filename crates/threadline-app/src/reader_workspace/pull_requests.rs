use super::*;
use crate::palette::Palette;
use gpui_kit::{
    AnyElement, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    StatefulInteractiveElement, Styled, UniformListScrollHandle,
    component::{
        Disableable, Selectable,
        button::{Button, ButtonVariants},
    },
    div,
    prelude::FluentBuilder,
    uniform_list,
};
use std::rc::Rc;
use threadline_storage::reader::{PullInboxGroup, PullInboxRow};

#[derive(Default)]
pub(super) struct PullRequestList {
    data: Rc<InboxData>,
    loading: bool,
    pending: bool,
    failed: bool,
    pub(super) selection: u64,
    cursor: Option<usize>,
    scroll: UniformListScrollHandle,
}

impl PullRequestList {
    pub(super) fn selection_changed(&mut self) {
        self.selection += 1;
        self.cursor = None;
        self.data = Rc::default();
        self.failed = false;
        self.scroll = Default::default();
    }

    fn replace(&mut self, data: InboxData, focused: bool) {
        let previous_position = self.cursor.map(|index| self.data.scroll_index(index));
        let selected = self.cursor.and_then(|index| self.data.rows.get(index));
        self.cursor = selected.and_then(|old| {
            data.rows
                .iter()
                .position(|new| new.row.item == old.row.item)
        });
        if let Some(index) = self.cursor {
            let position = data.scroll_index(index);
            if focused && previous_position != Some(position) {
                self.scroll
                    .scroll_to_item(position, gpui_kit::ScrollStrategy::Nearest);
            }
        }
        self.data = Rc::new(data);
    }
}

#[derive(Default)]
struct InboxData {
    rows: Vec<PullInboxRow>,
    // Each header takes up one virtual row.
    headers: Vec<(usize, PullInboxGroup, usize)>,
}

impl InboxData {
    fn scroll_index(&self, row: usize) -> usize {
        if row == 0 {
            return 0;
        }
        row + self
            .headers
            .iter()
            .enumerate()
            .take_while(|(group_index, (start, _, _))| *start - *group_index <= row)
            .count()
    }

    fn new(rows: Vec<PullInboxRow>) -> Self {
        let mut offset = 0;
        let headers = rows
            .chunk_by(|a, b| a.group == b.group)
            .map(|group| {
                let header = (offset, group[0].group, group.len());
                offset += 1 + group.len();
                header
            })
            .collect();
        Self { rows, headers }
    }
}

fn group_heading(group: PullInboxGroup, palette: Palette) -> (&'static str, gpui_kit::Hsla) {
    match group {
        PullInboxGroup::NeedsReview => ("Needs review", palette.warn),
        PullInboxGroup::ChangesRequested => ("Changes requested", palette.bad),
        PullInboxGroup::Approved => ("Approved", palette.good),
        PullInboxGroup::Draft => ("Drafts", palette.muted),
        PullInboxGroup::OtherOpen => ("Other open", palette.accent),
    }
}

impl ReaderWorkspace {
    pub(super) fn show_pull_requests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_inbox_detail();
        self.surface = Surface::PullRequests;
        self.initial_browse = None;
        self.layout_options_open = false;
        self.refresh_pull_requests(window, cx);
        self.inbox_focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn refresh_pull_requests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account else { return };
        if self.pull_requests.loading {
            self.pull_requests.pending = true;
            return;
        }
        self.pull_requests.loading = true;
        let selection = self.pull_requests.selection;
        self.launch(
            window,
            cx,
            move |store| store.pull_inbox(account).map(InboxData::new),
            move |this, result, window, cx| {
                this.pull_requests.loading = false;
                if selection == this.pull_requests.selection {
                    this.pull_requests.failed = result.is_err();
                    if let Ok(data) = result {
                        this.pull_requests
                            .replace(data, this.inbox_focus.is_focused(window));
                    }
                }
                if std::mem::take(&mut this.pull_requests.pending)
                    && this.surface == Surface::PullRequests
                {
                    this.refresh_pull_requests(window, cx);
                }
            },
        );
    }

    fn open_inbox_item(&mut self, item: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        if self.layout_busy {
            return;
        }
        let Some(index) = self
            .pull_requests
            .data
            .rows
            .iter()
            .position(|r| r.row.item == item)
        else {
            return;
        };
        self.pull_requests.cursor = Some(index);
        self.open(item, None, OpenTab::Inbox, window, cx);
        self.focus_active(window);
    }

    fn inbox_key(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        row: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let list = &mut self.pull_requests;
        let Some(last) = list.data.rows.len().checked_sub(1) else {
            return;
        };
        let current = row
            .filter(|index| *index <= last)
            .or(list.cursor.filter(|index| *index <= last));
        let index = match event.keystroke.key.as_str() {
            "down" => current.map_or(0, |index| (index + 1).min(last)),
            "up" => current.map_or(last, |index| index.saturating_sub(1)),
            "home" => 0,
            "end" => last,
            "enter" if self.inbox_focus.is_focused(window) => {
                let item = list.data.rows[current.unwrap_or(0)].row.item;
                self.open_inbox_item(item, window, cx);
                cx.stop_propagation();
                return;
            }
            _ => return,
        };
        list.cursor = Some(index);
        list.scroll.scroll_to_item(
            list.data.scroll_index(index),
            gpui_kit::ScrollStrategy::Nearest,
        );
        self.inbox_focus.focus(window, cx);
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn pull_requests_surface(
        &self,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = &self.pull_requests;
        let data = Rc::clone(&state.data);
        let cursor = state.cursor;
        let mut content = div()
            .id("reader-pull-inbox")
            .accessibility_id("reader-pull-inbox")
            .role(Role::Group)
            .aria_label(
                "Pull requests. Use the arrow keys to select a pull request and Enter to open it.",
            )
            .track_focus(&self.inbox_focus)
            .tab_stop(true)
            .on_key_down(
                cx.listener(|this, event, window, cx| this.inbox_key(event, None, window, cx)),
            )
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(palette.panel)
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(palette.border)
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Pull requests"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(palette.muted)
                            .child("Open pull requests in monitored repositories"),
                    ),
            );
        if state.failed {
            content = content.child(
                div()
                    .id("pull-inbox-error")
                    .px_4()
                    .py_2()
                    .role(Role::Status)
                    .child("Couldn’t read the downloaded pull requests. Use Refresh all to retry."),
            );
        }
        if data.rows.is_empty() {
            let message = if state.loading {
                "Loading downloaded pull requests…"
            } else if !self.repositories.iter().any(|repo| repo.selected) {
                "Select a repository in Settings to see its pull requests."
            } else {
                "No open pull requests are cached. Choose Refresh all to check GitHub."
            };
            if !state.failed {
                content = content.child(
                    div()
                        .id("pull-inbox-empty")
                        .px_4()
                        .py_3()
                        .text_sm()
                        .text_color(palette.muted)
                        .role(Role::Status)
                        .aria_label(message)
                        .child(message),
                );
            }
            return content.into_any_element();
        }
        let reader = cx.weak_entity();
        let disabled = self.layout_busy;
        let list = uniform_list(
            "reader-pull-inbox-list",
            data.rows.len() + data.headers.len(),
            move |range, _, _| {
                range
                    .map(|index| {
                        let header_count = data
                            .headers
                            .partition_point(|(start, _, _)| *start <= index);
                        let (start, group, count) = data.headers[header_count - 1];
                        if start == index {
                            let (label, color) = group_heading(group, palette);
                            return div()
                                .id(format!("pull-group-{start}"))
                                .role(Role::Heading)
                                .aria_label(format!("{label}, {count}"))
                                .h(px(48.))
                                .px_4()
                                .flex()
                                .items_center()
                                .gap_2()
                                .bg(palette.surface)
                                .child(div().size(px(8.)).rounded_full().bg(color))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(palette.muted)
                                        .child(count.to_string()),
                                )
                                .into_any_element();
                        }
                        let row_index = index - header_count;
                        let row = &data.rows[row_index].row;
                        let item = row.item;
                        let title = row.title.as_deref().unwrap_or("Title not downloaded");
                        let route = format!("{}/{} #{}", row.owner, row.name, row.number);
                        let id = format!("pull-inbox-item-{}", item.0);
                        let reader = reader.clone();
                        let keys = reader.clone();
                        let button = Button::new(id.clone())
                            .accessibility_id(id)
                            .accessibility_label(format!("{title}, {route}"))
                            .tooltip(format!("{title} · {route}"))
                            .ghost()
                            .selected(cursor == Some(row_index))
                            .w_full()
                            .h_full()
                            .disabled(disabled)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .child(
                                        div()
                                            .w_full()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_sm()
                                            .child(title.to_owned()),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_xs()
                                            .text_color(palette.muted)
                                            .child(route.clone()),
                                    ),
                            )
                            .on_click(move |_, window, cx| {
                                let _ = reader.update(cx, |this, cx| {
                                    this.open_inbox_item(item, window, cx);
                                });
                            });
                        div()
                            .id(format!("pull-inbox-row-{}", item.0))
                            .role(Role::ListItem)
                            .aria_label(format!("{title}, {route}"))
                            .when(cursor == Some(row_index), |row| {
                                row.aria_active_descendant()
                            })
                            .on_key_down(move |event, window, cx| {
                                let _ = keys.update(cx, |this, cx| {
                                    this.inbox_key(event, Some(row_index), window, cx)
                                });
                            })
                            .h(px(48.))
                            .px_2()
                            .border_b_1()
                            .border_color(palette.border)
                            .child(button)
                            .into_any_element()
                    })
                    .collect()
            },
        )
        .track_scroll(&state.scroll)
        .flex_1()
        .min_h_0();
        content.child(list).into_any_element()
    }
}
