use eframe::egui::{
    Align2, Checkbox, Context, Event, Frame, Id, Key, Margin, Modifiers, Panel, Rect, Response,
    RichText, TextEdit, Ui, pos2, text::CCursorRange, vec2,
};

use super::{
    Browser, Tab,
    chrome::caption,
    icons::{self, Icon},
};
use crate::{
    engine::{Action, CLEAR_DATA, Engine},
    ui::theme::palette,
};

// Leave room for the header and up to four UTF-16 bytes per character on Linux.
const MAX_QUERY: usize = 16_000;

pub(super) fn shortcut_pressed(ctx: &Context) -> bool {
    ctx.input(|i| {
        i.events.iter().any(|event| {
            matches!(event, Event::Key { key: Key::F, pressed: true, modifiers, .. }
                if modifiers.matches_exact(Modifiers::COMMAND))
        })
    })
}

#[derive(Default)]
pub(super) struct FindBar {
    pub(super) open: bool,
    pub(super) query: String,
    pub(super) result: Option<(u64, u64)>,
    pub(super) match_case: bool,
    pub(super) reveal_match: bool,
    focused: bool,
    selection_request: Option<u64>,
}

fn select_text(ctx: &Context, id: Id, text: &str) {
    ctx.memory_mut(|m| m.request_focus(id));
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::select_all_str(text)));
    state.store(ctx, id);
}

impl FindBar {
    fn field(&mut self, ui: &mut Ui, id: Id, rect: Rect, no_matches: bool) -> Response {
        let focused = ui.memory(|m| m.has_focus(id));
        let (fill, border) = if no_matches {
            (palette(ui).error_fill, palette(ui).error)
        } else {
            (
                palette(ui).surface,
                if focused {
                    palette(ui).blue
                } else {
                    palette(ui).line
                },
            )
        };
        let frame = Frame::NONE
            .fill(fill)
            .corner_radius(15.)
            .stroke((if focused { 1.5 } else { 1. }, border))
            .inner_margin(Margin {
                left: 29,
                right: 10,
                top: 4,
                bottom: 4,
            });
        let edit = ui.place(
            rect,
            TextEdit::singleline(&mut self.query)
                .id(id)
                .char_limit(MAX_QUERY)
                .hint_text("Find in page")
                .text_color(palette(ui).ink)
                .align(Align2::LEFT_CENTER)
                .frame(frame),
        );
        icons::draw(
            ui.painter(),
            rect.left_center() + vec2(15., 0.),
            Icon::Search,
            palette(ui).muted,
            0.78,
        );

        edit
    }
}

impl Tab {
    pub(super) fn can_find(&self) -> bool {
        !self.crashed && self.url != CLEAR_DATA
    }

    fn find_id(&self) -> Id {
        Id::unique(("find", self.id))
    }

    pub(super) fn search(&mut self, engine: Option<&Engine>) {
        self.find.result = None;
        self.find.selection_request = None;

        if let (Some(engine), Some(view)) = (engine, self.view) {
            engine.find(view, &self.find.query, self.find.match_case);
        } else if !self.is_local_settings() && !self.find.query.is_empty() {
            self.find.result = Some((0, 0));
        }
    }
}

impl Browser {
    pub(super) fn page_for_find_shortcut(&self, ctx: &Context) -> Option<u64> {
        let tab = &self.tabs[self.active];
        let view = tab.view?;

        (self.shown == Some(view)
            && self.focused
            && !tab.url.is_empty()
            && tab.can_find()
            && !self.focus_address
            && !self.editing_chrome(ctx)
            && !self.passwords.has_site_prompt()
            && ctx.input(|i| i.focused))
        .then_some(view)
    }

    pub(super) fn editing_chrome(&self, ctx: &Context) -> bool {
        let tab = &self.tabs[self.active];

        tab.find.focused || ctx.memory(|m| m.has_focus(Self::address_id()))
    }

    pub(super) fn open_find(&mut self, ctx: &Context) {
        let tab = &mut self.tabs[self.active];
        if !tab.can_find() {
            return;
        }

        self.focus_address = false;
        let selection = match (&mut self.engine, tab.view) {
            (Some(engine), Some(view)) => Some(engine.request_selected_text(view)),
            _ => None,
        };

        if !tab.find.open && !tab.find.query.is_empty() {
            tab.search(self.engine.as_ref());
        }

        tab.find.open = true;
        tab.find.selection_request = selection;
        select_text(ctx, tab.find_id(), &tab.find.query);
    }

    pub(super) fn find_selection(&mut self, ctx: &Context, request: u64, text: String) {
        let tab = &mut self.tabs[self.active];
        if tab.find.selection_request != Some(request)
            || !ctx.memory(|m| m.has_focus(tab.find_id()))
        {
            return;
        }

        tab.find.selection_request = None;
        if text.trim().is_empty() || text.chars().count() > MAX_QUERY {
            return;
        }

        tab.find.query = text.replace(['\r', '\n'], " ");
        select_text(ctx, tab.find_id(), &tab.find.query);
        tab.search(self.engine.as_ref());
    }

    pub(super) fn find_again(&mut self, ctx: &Context, action: Action) {
        let tab = &mut self.tabs[self.active];
        if !tab.can_find() {
            return;
        }

        if tab.find.query.is_empty() {
            self.open_find(ctx);
            return;
        }

        tab.find.selection_request = None;
        if !tab.find.open {
            self.focus_address = false;
            tab.find.open = true;
            select_text(ctx, tab.find_id(), &tab.find.query);

            if tab.find.result.is_none() {
                tab.search(self.engine.as_ref());
                return;
            }
        }

        if !tab.is_local_settings() {
            self.act(ctx, action);
            return;
        }

        if let Some((index, count)) = tab.find.result
            && count > 0
        {
            let next = if matches!(action, Action::FindPrevious) {
                (index + count - 1) % count
            } else {
                (index + 1) % count
            };
            tab.find.result = Some((next, count));
            tab.find.reveal_match = true;
            ctx.request_repaint();
        }
    }

    pub(super) fn close_find(&mut self, ctx: &Context) {
        let tab = &mut self.tabs[self.active];
        tab.find.open = false;
        tab.find.focused = false;
        tab.find.selection_request = None;
        ctx.memory_mut(|m| m.surrender_focus(tab.find_id()));
        self.act(ctx, Action::EndFind);
    }

    pub(super) fn find_bar(&mut self, ui: &mut Ui) {
        if !self.tabs[self.active].find.open {
            return;
        }

        Panel::bottom("find bar")
            .exact_size(44.)
            .frame(Frame::NONE.fill(palette(ui).bar))
            .show_separator_line(false)
            .show(ui, |ui| self.find_controls(ui));
    }

    fn find_controls(&mut self, ui: &mut Ui) {
        let area = ui.max_rect();
        let row = area.shrink2(vec2(12., 7.));
        let at = |x| Rect::from_center_size(pos2(x, row.center().y), vec2(28., 28.));

        let compact = row.width() < 395.;
        let x = row.left()
            + if compact {
                (row.width() - 220.).max(88.)
            } else {
                (row.width() - 304.).clamp(124., 260.)
            };
        let end = at(row.right() - 12.);
        ui.painter()
            .hline(area.x_range(), area.top() + 0.5, (1., palette(ui).line));

        let id = self.tabs[self.active].find_id();
        let focused = ui.memory(|m| m.has_focus(id)) && !self.blocked(ui.ctx());
        let enter = |mods| focused && ui.input_mut(|i| i.consume_key(mods, Key::Enter));

        let previous = enter(Modifiers::SHIFT);
        let next = enter(Modifiers::NONE);

        let find = &mut self.tabs[self.active].find;
        let no_matches = matches!(find.result, Some((_, 0)));
        let edit = find.field(ui, id, row.with_max_x(x), no_matches);
        let enabled = !find.query.is_empty() && !no_matches;
        let up = icons::button(
            ui,
            at(x + 21.),
            Icon::Up,
            "Previous match  ·  Shift+Enter",
            enabled,
        );
        let down = icons::button(ui, at(x + 51.), Icon::Down, "Next match  ·  Enter", enabled);

        let colors = palette(ui);
        let inactive = &mut ui.visuals_mut().widgets.inactive;
        inactive.bg_fill = colors.surface;
        inactive.bg_stroke = (1., colors.muted).into();
        inactive.fg_stroke = (1.5, colors.blue).into();
        let case_label = if compact { "Aa" } else { "Match Case" };
        let case = ui
            .place(
                row.with_min_x(x + 76.)
                    .with_max_x(x + if compact { 120. } else { 173. }),
                Checkbox::new(
                    &mut find.match_case,
                    RichText::new(case_label).color(colors.ink),
                ),
            )
            .on_hover_text("Match case");
        let close = icons::button(ui, end, Icon::Close, "Close find bar  ·  Esc", true);

        if let Some((index, count)) = find.result {
            let status = row
                .with_min_x(case.rect.right() + 8.)
                .with_max_x(end.left() - 6.);
            let label = match count {
                0 => "No matches".to_owned(),
                1 => "1 of 1 match".to_owned(),
                _ if status.width() < 138. => format!("{} of {count}", index + 1),
                _ => format!("{} of {count} matches", index + 1),
            };
            caption(
                ui,
                status,
                &label,
                if no_matches {
                    palette(ui).error
                } else {
                    palette(ui).ink
                },
            );
        }

        if up.clicked() || down.clicked() || case.clicked() {
            edit.request_focus();
        }

        find.focused = [&edit, &up, &down, &case, &close]
            .into_iter()
            .any(Response::has_focus);

        if close.clicked() {
            self.close_find(ui.ctx());
        } else if edit.changed() || case.changed() {
            self.tabs[self.active].search(self.engine.as_ref());
        } else if previous || up.clicked() {
            self.find_again(ui.ctx(), Action::FindPrevious);
        } else if next || down.clicked() {
            self.find_again(ui.ctx(), Action::FindNext);
        }
    }
}
