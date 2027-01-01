use std::collections::HashSet;

use eframe::egui::{
    self, Button, Color32, CursorIcon, DragAndDrop, Event, FontId, Key, Modifiers, PointerButton,
    Popup, Rect, Response, ScrollArea, Sense, StrokeKind, TextEdit, Ui, UiBuilder, vec2,
};

use super::{
    BookmarkUi, Bookmarks, Browser, Icon, Item, Location, TabTarget, Transfer, columns, icons,
    item_icon, menu_style,
};
use crate::{
    bookmarks::Dates,
    profile::Store,
    ui::{chrome::caption_at_size, theme::palette},
};

const ROW_HEIGHT: f32 = 25.;

type Row<'a> = (Location, &'a Item);

#[derive(Default)]
pub(super) struct Selection {
    pub(super) locations: HashSet<Location>,
    pub(super) sidebar: bool,
    pub(super) anchor: Option<Location>,
    reveal: bool,
}

impl Selection {
    pub(super) fn folder(folder: &Location) -> Self {
        if folder.depth() == 0 {
            return Self::default();
        }

        Self {
            locations: HashSet::from([folder.clone()]),
            sidebar: true,
            ..Self::default()
        }
    }

    fn single(&self) -> Option<&Location> {
        if self.locations.len() == 1 {
            return self.locations.iter().next();
        }

        None
    }

    fn click(&mut self, rows: &[Row], index: usize, modifiers: Modifiers) {
        if self.sidebar {
            *self = Self::default();
        }

        let location = &rows[index].0;
        if !modifiers.command {
            self.locations.clear();
        }

        if modifiers.shift
            && let Some(anchor) = &self.anchor
            && let Some(start) = rows.iter().position(|(loc, _)| loc == anchor)
        {
            let range = &rows[start.min(index)..=start.max(index)];
            self.locations
                .extend(range.iter().map(|(loc, _)| loc.clone()));
            return;
        }

        self.anchor = Some(location.clone());
        if !self.locations.remove(location) {
            self.locations.insert(location.clone());
        }
    }

    fn sources(&self) -> Vec<Location> {
        let mut sources: Vec<_> = self
            .locations
            .iter()
            .filter(|loc| !loc.has_selected_parent(&self.locations))
            .cloned()
            .collect();
        sources.sort_unstable();

        sources
    }
}

pub(super) enum Clipboard {
    Cut(Vec<Location>),
    Copy(Vec<Item>),
}

impl Clipboard {
    // egui delivers the paste shortcut only when the system clipboard has content.
    fn text(&self, data: &Bookmarks) -> String {
        fn line(item: &Item) -> &str {
            item.url().unwrap_or_else(|| item.name())
        }

        let lines: Vec<_> = match self {
            Self::Cut(sources) => sources
                .iter()
                .filter_map(|loc| data.item(loc))
                .map(line)
                .collect(),
            Self::Copy(items) => items.iter().map(line).collect(),
        };

        lines.join("\n")
    }

    fn place(&self, data: &mut Bookmarks, position: Location) -> anyhow::Result<(Location, usize)> {
        match self {
            Self::Cut(sources) => {
                let first = data.move_items(sources, position)?;

                Ok((first, sources.len()))
            }
            Self::Copy(items) => {
                let dates = Dates::now();
                let copies = items.iter().map(|item| item.duplicate(dates)).collect();
                data.insert_items(&position, copies)?;

                Ok((position, items.len()))
            }
        }
    }
}

enum Action {
    Browse(Location),
    Open(TabTarget),
    SelectAll,
    Edit,
    Remove,
    Cut,
    Copy,
    Paste(Location),
    Move(Location),
}

struct BookmarkDrag {
    folder: bool,
}

impl BookmarkDrag {
    // A gap between groups can be after the last folder or before the first link.
    fn slot(&self, rows: &[Row], gap: usize) -> Option<usize> {
        if let Some((loc, item)) = rows.get(gap)
            && item.is_folder() == self.folder
        {
            return Some(loc.split().1);
        }

        if gap == 0 {
            return self.folder.then_some(0);
        }

        let (loc, item) = &rows[gap - 1];

        (item.is_folder() == self.folder).then(|| loc.split().1 + 1)
    }
}

impl BookmarkUi {
    pub(super) fn show_folder(&mut self, folder: Location) {
        if self.folder != folder || !self.search.trim().is_empty() {
            self.layout.item_scroll = 0.;
            self.layout.restore_items = false;
        }

        self.collapsed
            .retain(|loc| loc == &folder || !loc.contains(&folder));
        self.folder = folder;
        self.search.clear();
        self.selection = Selection::default();
        self.status = None;
    }

    pub(super) fn reset_positions(&mut self) {
        self.selection = Selection::default();
        if matches!(self.clipboard, Some(Clipboard::Cut(_))) {
            self.clipboard = None;
        }
    }

    pub(super) fn relocate_folders(
        &mut self,
        sources: &[Location],
        destination: Option<&Location>,
    ) {
        self.collapsed = self
            .collapsed
            .drain()
            .filter_map(|folder| folder.relocated(sources, destination))
            .collect();
    }

    fn paste_folder(&self) -> &Location {
        if self.selection.sidebar
            && let Some(folder) = self.selection.single()
        {
            return folder;
        }

        &self.folder
    }

    fn is_cut(&self, location: &Location) -> bool {
        matches!(&self.clipboard, Some(Clipboard::Cut(sources)) if sources.contains(location))
    }

    fn controls(&mut self, ui: &mut Ui, data: &Bookmarks) -> bool {
        ui.style_mut().override_font_id = Some(FontId::proportional(12.));
        ui.spacing_mut().item_spacing = vec2(4., 2.);
        ui.spacing_mut().button_padding = vec2(5., 1.);
        ui.spacing_mut().interact_size.y = 20.;

        let search = ui
            .horizontal(|ui| {
                if ui.button("Import HTML…").clicked() {
                    self.transfer = Some(Transfer::Import);
                }
                if ui.button("Export HTML…").clicked() {
                    self.transfer = Some(Transfer::Export);
                }
                if ui
                    .button("Restore icons…")
                    .on_hover_text(
                        "Fill missing icons from a bookmarks HTML file without adding bookmarks",
                    )
                    .clicked()
                {
                    self.transfer = Some(Transfer::RestoreIcons);
                }
                ui.add(
                    TextEdit::singleline(&mut self.search)
                        .hint_text("Search all bookmarks")
                        .desired_width(f32::INFINITY),
                )
            })
            .inner;

        if search.changed() {
            self.selection = Selection::default();
            self.status = None;
        }

        ui.horizontal(|ui| {
            if arrow(ui, Icon::Up, "Parent folder", self.folder.depth() > 0) {
                self.show_folder(self.folder.split().0);
            }

            let width = ui.available_width() - 184.;
            if self.picker.show(ui, data, &mut self.folder, None, width) {
                self.show_folder(self.folder.clone());
            }

            if ui.button("New bookmark").clicked() {
                self.new_bookmark(self.folder.clone());
            }
            if ui.button("New folder").clicked() {
                self.new_folder(self.folder.clone());
            }
        });

        search.has_focus() || search.lost_focus()
    }

    pub(super) fn rows<'a>(&self, data: &'a Bookmarks) -> Vec<Row<'a>> {
        let query = self.search.trim().to_lowercase();
        if query.is_empty() {
            return data
                .entries(&self.folder)
                .iter()
                .enumerate()
                .map(|(i, item)| (self.folder.child(i), item))
                .collect();
        }

        let mut rows = Vec::new();
        data.visit(|parent, items| {
            for (i, item) in items.iter().enumerate() {
                if item.name().to_lowercase().contains(&query)
                    || matches!(item, Item::Link(link) if link.url.to_lowercase().contains(&query)
                        || link.page_title.to_lowercase().contains(&query))
                {
                    rows.push((parent.child(i), item));
                }
            }
        });

        rows
    }

    fn shortcut(&mut self, ui: &Ui, data: &Bookmarks) -> Option<Action> {
        if Popup::is_any_open(ui.ctx()) || DragAndDrop::has_any_payload(ui.ctx()) {
            return None;
        }

        ui.input_mut(|input| {
            if matches!(self.clipboard, Some(Clipboard::Cut(_)))
                && input.consume_key(Modifiers::NONE, Key::Escape)
            {
                self.clipboard = None;
                self.status = None;
                return None;
            }

            let paste = || Action::Paste(self.paste_folder().clone());
            let open = Action::Open(TabTarget::Current);
            for (modifiers, key, action) in [
                (Modifiers::COMMAND, Key::A, Action::SelectAll),
                (Modifiers::COMMAND, Key::X, Action::Cut),
                (Modifiers::COMMAND, Key::C, Action::Copy),
                (Modifiers::COMMAND, Key::V, paste()),
                (Modifiers::NONE, Key::Enter, open),
                (Modifiers::NONE, Key::Delete, Action::Remove),
                (Modifiers::NONE, Key::F2, Action::Edit),
            ] {
                if input.consume_key(modifiers, key) {
                    return Some(action);
                }
            }

            input.events.iter().find_map(|event| match event {
                Event::Cut => Some(Action::Cut),
                Event::Copy => Some(Action::Copy),
                Event::Paste(text) => (self.clipboard.as_ref()?.text(data) == *text).then(paste),
                _ => None,
            })
        })
    }

    fn summary(&mut self, store: &Store<Bookmarks>) -> String {
        fn count_links(items: &[Item]) -> usize {
            items.iter().filter_map(Item::url).count()
        }

        let data = &store.data;
        let total = match self.bookmark_total {
            Some((generation, total)) if generation == store.generation => total,
            _ => {
                let mut total = 0;
                data.visit(|_, items| total += count_links(items));
                self.bookmark_total = Some((store.generation, total));

                total
            }
        };

        let selected = self.selection.locations.len();
        let current = count_links(data.entries(&self.folder));
        let path = self.folder.label(data);
        let noun = |count| if count == 1 { "bookmark" } else { "bookmarks" };

        format!(
            "{selected} selected   ·   {total} {} total.  {current} {} in {path}",
            noun(total),
            noun(current)
        )
    }

    fn toolbar(&mut self, ui: &mut Ui, store: &Store<Bookmarks>, action: &mut Option<Action>) {
        let summary = self.summary(store);
        let data = &store.data;
        let any = !self.selection.locations.is_empty();
        let single = self.selection.single();
        let editable = single
            .and_then(|loc| data.item(loc))
            .is_some_and(|item| !matches!(item, Item::Separator));

        ui.horizontal(|ui| {
            for (label, hint, enabled, command) in [
                ("Cut", "Cut (Ctrl+X)", any, Action::Cut),
                ("Copy", "Copy (Ctrl+C)", any, Action::Copy),
                (
                    "Paste",
                    "Paste into folder (Ctrl+V)",
                    self.clipboard.is_some(),
                    Action::Paste(self.paste_folder().clone()),
                ),
                (
                    "Open",
                    "Open (Enter)",
                    editable,
                    Action::Open(TabTarget::Current),
                ),
                ("Edit", "Edit (F2)", editable, Action::Edit),
                ("Remove", "Remove (Delete)", any, Action::Remove),
            ] {
                if ui
                    .add_enabled(enabled, Button::new(label))
                    .on_hover_text(hint)
                    .clicked()
                {
                    *action = Some(command);
                }
            }

            let mut up = None;
            let mut down = None;
            if let Some(loc) = single
                && !self.selection.sidebar
                && self.sort.is_none()
                && self.search.trim().is_empty()
            {
                let items = data.entries(&self.folder);
                let i = loc.split().1;
                let same_group = |&j: &usize| items[j].is_folder() == items[i].is_folder();
                up = (0..i).rfind(same_group);
                down = (i + 1..items.len()).find(same_group).map(|j| j + 1);
            }

            for (icon, hint, slot) in [(Icon::Up, "Move up", up), (Icon::Down, "Move down", down)] {
                if arrow(ui, icon, hint, slot.is_some())
                    && let Some(i) = slot
                {
                    *action = Some(Action::Move(self.folder.child(i)));
                }
            }

            ui.add(egui::Label::new(egui::RichText::new(summary).weak()).truncate());
        });
    }

    fn context_menu(
        &mut self,
        hit: &Response,
        loc: &Location,
        item: Option<&Item>,
        action: &mut Option<Action>,
    ) {
        if !hit.enabled() {
            return;
        }

        Popup::context_menu(hit).style(menu_style).show(|ui| {
            if let Some(item) = item {
                if self.selection.single().is_some() && !matches!(item, Item::Separator) {
                    if ui.button("Open").clicked() {
                        *action = Some(Action::Open(TabTarget::Current));
                    }
                    if ui.button("Edit…").clicked() {
                        *action = Some(Action::Edit);
                    }
                    ui.separator();
                }

                if ui.button("Cut").clicked() {
                    *action = Some(Action::Cut);
                }
                if ui.button("Copy").clicked() {
                    *action = Some(Action::Copy);
                }
            }

            let (label, folder) = match item {
                Some(Item::Folder { .. }) => ("Paste into folder", loc.clone()),
                Some(_) => ("Paste", loc.split().0),
                None => ("Paste", loc.clone()),
            };
            if ui
                .add_enabled(self.clipboard.is_some(), Button::new(label))
                .clicked()
            {
                *action = Some(Action::Paste(folder.clone()));
            }
            if item.is_some() && ui.button("Remove").clicked() {
                *action = Some(Action::Remove);
            }

            ui.separator();
            if ui.button("New folder…").clicked() {
                self.new_folder(folder);
                ui.close();
            } else if ui.button("New bookmark…").clicked() {
                self.new_bookmark(folder);
                ui.close();
            } else if action.is_some() {
                ui.close();
            }
        });
    }

    fn sidebar(&mut self, ui: &mut Ui, data: &Bookmarks, action: &mut Option<Action>) {
        ui.spacing_mut().item_spacing.y = 0.;
        ui.horizontal(|ui| {
            ui.set_height(ROW_HEIGHT);
            ui.add_space(4.);
            if ui
                .add_enabled(!self.collapsed.is_empty(), Button::new("Expand all"))
                .clicked()
            {
                self.collapsed.clear();
            }
            if ui.button("Collapse all").clicked() {
                data.visit(|folder, items| {
                    if items.iter().any(Item::is_folder) {
                        self.collapsed.insert(folder.clone());
                    }
                });
                if self.selection.sidebar {
                    self.selection = Selection::default();
                }
            }
        });

        let mut folders = Vec::new();
        data.visit_branches(|folder, items| {
            folders.push((folder.clone(), items));

            !self.collapsed.contains(folder)
        });

        let mut scroll = ScrollArea::vertical()
            .id_salt("bookmark_folders")
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.layout.restore_folders) {
            scroll = scroll.vertical_scroll_offset(self.layout.folder_scroll);
        }

        let area = scroll.show_rows(ui, ROW_HEIGHT, folders.len(), |ui, range| {
            scroll_while_dragging(ui);

            for (folder, items) in &folders[range] {
                self.folder_row(ui, data, folder, items, action);
            }
        });
        self.layout.folder_scroll = area.state.clamped_offset().y;

        self.blank_area(ui, area.inner_rect, folders.len(), false, action);
    }

    fn folder_row(
        &mut self,
        ui: &mut Ui,
        data: &Bookmarks,
        folder: &Location,
        items: &[Item],
        action: &mut Option<Action>,
    ) {
        let sense = if folder.depth() == 0 {
            Sense::click()
        } else {
            Sense::click_and_drag()
        };
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ROW_HEIGHT));
        let mut hit = ui.interact(rect, ui.scope_id().with(folder), sense);
        let dragging = hit.drag_started_by(PointerButton::Primary);
        if dragging {
            hit.dnd_set_drag_payload(BookmarkDrag { folder: true });
        }
        if hit.clicked() {
            *action = Some(Action::Browse(folder.clone()));
        }

        let selected = self.selection.sidebar && self.selection.locations.contains(folder);
        let name = folder.folder_name(data);
        hit.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
        if selected {
            draw_selection(ui, rect);
        } else if folder == &self.folder && self.search.trim().is_empty() {
            ui.painter().rect_filled(rect, 4, palette(ui).line);
        } else if hit.hovered() {
            ui.painter().rect_filled(rect, 4, palette(ui).hover);
        }

        let indent = (folder.depth() as f32 * 12.).min(rect.width() * 0.5);
        let icon = rect.left_center() + vec2(29. + indent, 0.);
        if items.iter().any(Item::is_folder) {
            let button = Rect::from_center_size(icon - vec2(19., 0.), vec2(20., ROW_HEIGHT));
            let toggle = ui
                .interact(button, hit.id.with("toggle"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let (arrow, label) = if self.collapsed.contains(folder) {
                (Icon::Right, "Expand")
            } else {
                (Icon::Down, "Collapse")
            };
            toggle.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{label} {name}"))
            });
            let color = if toggle.hovered() || toggle.has_focus() {
                palette(ui).blue
            } else {
                palette(ui).muted
            };
            icons::draw(ui.painter(), button.center(), arrow, color, 0.8);

            if toggle.clicked() && !self.collapsed.remove(folder) {
                self.collapsed.insert(folder.clone());
                if self.selection.sidebar
                    && !selected
                    && self
                        .selection
                        .single()
                        .is_some_and(|loc| folder.contains(loc))
                {
                    self.selection = Selection::default();
                }
            }
            hit |= toggle;
        }

        if dragging || hit.secondary_clicked() {
            self.selection = Selection::folder(folder);
            self.status = None;
        }

        icons::draw(ui.painter(), icon, Icon::Folder, palette(ui).muted, 0.8);
        caption_at_size(
            ui,
            rect.with_min_x(icon.x + 13.),
            name,
            palette(ui).ink,
            12.,
        );
        if self.is_cut(folder) {
            draw_cut(ui, rect);
        }
        if hit.dnd_hover_payload::<BookmarkDrag>().is_some() {
            self.drop_target(ui, &hit, folder, items.len(), None, action);
        }

        self.context_menu(&hit, folder, data.item(folder), action);
        hit.on_hover_ui(|ui| {
            ui.label(folder.label(data));
        });
    }

    fn drop_target(
        &self,
        ui: &Ui,
        hit: &Response,
        folder: &Location,
        index: usize,
        line: Option<f32>,
        action: &mut Option<Action>,
    ) {
        let selected = &self.selection.locations;
        if selected.is_empty() || selected.contains(folder) || folder.has_selected_parent(selected)
        {
            ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
            return;
        }

        if let Some(y) = line {
            ui.painter()
                .hline(hit.rect.x_range(), y, (2., palette(ui).blue));
        } else {
            ui.painter()
                .rect_stroke(hit.rect, 4, (2., palette(ui).blue), StrokeKind::Inside);
        }
        ui.ctx().set_cursor_icon(CursorIcon::Move);

        if hit.dnd_release_payload::<BookmarkDrag>().is_some() {
            *action = Some(Action::Move(folder.child(index)));
        }
    }

    fn row(&mut self, ui: &mut Ui, rows: &[Row], index: usize, action: &mut Option<Action>) {
        let reorder = self.search.trim().is_empty() && self.sort.is_none();
        let (loc, item) = &rows[index];
        let (rect, hit) = ui.allocate_exact_size(
            vec2(ui.available_width(), ROW_HEIGHT),
            Sense::click_and_drag(),
        );

        let dragging = hit.drag_started_by(PointerButton::Primary);
        if hit.clicked() {
            let modifiers = ui.input(|i| i.modifiers);
            self.selection.click(rows, index, modifiers);
            self.status = None;
            if hit.double_clicked() && !modifiers.command && !modifiers.shift {
                *action = Some(Action::Open(TabTarget::Current));
            }
        } else if hit.middle_clicked() {
            self.selection.click(rows, index, Modifiers::NONE);
            *action = Some(Action::Open(TabTarget::NewFromBookmark));
        } else if (dragging || hit.secondary_clicked())
            && (self.selection.sidebar || !self.selection.locations.contains(loc))
        {
            self.selection.click(rows, index, Modifiers::NONE);
        }

        if dragging {
            hit.dnd_set_drag_payload(BookmarkDrag {
                folder: item.is_folder(),
            });
        }

        let selected = !self.selection.sidebar && self.selection.locations.contains(loc);
        draw_row(ui, &hit, item, selected, self.is_cut(loc), index);

        if let Some(drag) = hit.dnd_hover_payload::<BookmarkDrag>()
            && let Some(pointer) = ui.ctx().pointer_interact_pos()
        {
            let dy = pointer.y - rect.center().y;
            if let Item::Folder { children, .. } = item
                && (!reorder || dy.abs() < rect.height() * 0.32)
            {
                self.drop_target(ui, &hit, loc, children.len(), None, action);
            } else if reorder {
                let below = dy > 0.;
                let y = if below { rect.bottom() } else { rect.top() };
                if let Some(slot) = drag.slot(rows, index + usize::from(below)) {
                    self.drop_target(ui, &hit, &self.folder, slot, Some(y), action);
                } else {
                    ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
                }
            }
        }

        self.context_menu(&hit, loc, Some(item), action);
    }

    fn list(&mut self, ui: &mut Ui, rows: &mut [Row], action: &mut Option<Action>) {
        let browsing = self.search.trim().is_empty();
        ui.spacing_mut().item_spacing.y = 0.;
        columns::header(ui, &mut self.sort);
        if let Some(sort) = self.sort {
            sort.apply(rows);
        }
        rows.sort_by_key(|(_, item)| !item.is_folder());

        let mut scroll = ScrollArea::vertical()
            .id_salt((&self.folder, browsing, self.sort))
            .auto_shrink([false, false]);
        if std::mem::take(&mut self.layout.restore_items) {
            scroll = scroll.vertical_scroll_offset(self.layout.item_scroll);
        }

        if std::mem::take(&mut self.selection.reveal)
            && let Some(index) = rows
                .iter()
                .position(|(loc, _)| self.selection.locations.contains(loc))
        {
            let bottom = ROW_HEIGHT * (index + self.selection.locations.len()) as f32;
            let offset = (bottom - ui.available_height()).clamp(0., ROW_HEIGHT * index as f32);
            scroll = scroll.vertical_scroll_offset(offset);
        }

        let area = scroll.show_rows(ui, ROW_HEIGHT, rows.len().max(1), |ui, range| {
            if rows.is_empty() {
                ui.weak(if browsing {
                    "This folder is empty."
                } else {
                    "No matching bookmarks."
                });
                return;
            }

            scroll_while_dragging(ui);
            for index in range {
                self.row(ui, rows, index, action);
            }
        });

        self.layout.item_scroll = area.state.clamped_offset().y;
        self.blank_area(ui, area.inner_rect, rows.len(), browsing, action);
    }

    fn blank_area(
        &mut self,
        ui: &Ui,
        rect: Rect,
        count: usize,
        allow_drop: bool,
        action: &mut Option<Action>,
    ) {
        let end = rect.top() + ROW_HEIGHT * count as f32;
        if end >= rect.bottom() {
            return;
        }

        let blank = rect.with_min_y(end);
        let hit = ui.interact(blank, ui.scope_id().with("blank"), Sense::click());
        if hit.clicked() || hit.secondary_clicked() {
            self.selection = Selection::default();
        }
        if allow_drop && hit.dnd_hover_payload::<BookmarkDrag>().is_some() {
            self.drop_target(ui, &hit, &self.folder, count, Some(end), action);
        }

        self.context_menu(&hit, &self.folder.clone(), None, action);
    }

    fn footer(&self, ui: &mut Ui) {
        let message = if let Some(status) = &self.status {
            status.clone()
        } else if let Some(Clipboard::Cut(sources)) = &self.clipboard {
            format!(
                "{} cut   ·   Choose a folder and paste to move   ·   Esc to cancel",
                sources.len()
            )
        } else if let Some(Clipboard::Copy(items)) = &self.clipboard {
            format!("{} copied   ·   Choose a folder and paste", items.len())
        } else {
            "Ctrl-click to toggle  ·  Shift-click for a range  ·  Ctrl+A for all  ·  Double-click to open  ·  Drag to move".into()
        };

        ui.add(egui::Label::new(egui::RichText::new(&message).color(palette(ui).muted)).truncate())
            .on_hover_text(message);
    }
}

fn scroll_while_dragging(ui: &Ui) {
    if !DragAndDrop::has_payload_of_type::<BookmarkDrag>(ui.ctx())
        || !ui.rect_contains_pointer(ui.clip_rect())
    {
        return;
    }

    let Some(pos) = ui.ctx().pointer_interact_pos() else {
        return;
    };

    let clip = ui.clip_rect();
    let dt = ui.input(|i| i.stable_dt.min(0.05));
    if pos.y < clip.top() + ROW_HEIGHT {
        ui.scroll_with_delta(vec2(0., 420. * dt));
    } else if pos.y > clip.bottom() - ROW_HEIGHT {
        ui.scroll_with_delta(vec2(0., -420. * dt));
    }
}

fn arrow(ui: &mut Ui, icon: Icon, hint: &str, enabled: bool) -> bool {
    let hit = ui
        .add_enabled(enabled, Button::new("").min_size(vec2(20., 18.)))
        .on_hover_text(hint);
    let color = if enabled {
        palette(ui).ink
    } else {
        palette(ui).muted.gamma_multiply(0.4)
    };
    icons::draw(ui.painter(), hit.rect.center(), icon, color, 0.9);

    hit.clicked()
}

fn draw_selection(ui: &Ui, rect: Rect) {
    ui.painter().rect_filled(rect, 3, palette(ui).selected);
    ui.painter()
        .rect_filled(rect.with_max_x(rect.left() + 3.), 2, palette(ui).blue);
}

fn draw_cut(ui: &Ui, rect: Rect) {
    ui.painter()
        .rect_filled(rect, 3, palette(ui).surface.gamma_multiply(0.46));
}

fn draw_row(ui: &Ui, hit: &Response, item: &Item, selected: bool, cut: bool, index: usize) {
    let rect = hit.rect;
    if selected {
        draw_selection(ui, rect);
    } else if hit.hovered() {
        ui.painter().rect_filled(rect, 3, palette(ui).line);
    } else if index % 2 == 1 {
        ui.painter()
            .rect_filled(rect, 3, Color32::from_black_alpha(6));
    }

    if matches!(item, Item::Separator) {
        ui.painter().hline(
            rect.shrink(6.).x_range(),
            rect.center().y,
            (1., palette(ui).muted),
        );
        return;
    }

    item_icon(ui, item, rect.left_center() + vec2(14., 0.));
    columns::draw(ui, rect, item);

    if cut {
        draw_cut(ui, rect);
    }
}

impl Browser {
    pub(super) fn manager(&mut self, ui: &mut Ui, open: &mut Option<(String, TabTarget)>) {
        let state = &mut self.bookmark_ui;
        let data = &self.bookmarks.data;
        let typing = state.controls(ui, data);
        let show_sidebar = ui.available_width() >= 620.;
        if !show_sidebar && state.selection.sidebar {
            state.selection = Selection::default();
        }

        let mut action = if typing || state.editing() {
            None
        } else {
            state.shortcut(ui, data)
        };
        state.toolbar(ui, &self.bookmarks, &mut action);
        ui.separator();

        let height = (ui.available_height() - 24.).max(30.);
        let (mut rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        if show_sidebar {
            let split = rect.left() + (rect.width() * 0.24).min(260.);
            let side = rect.with_max_x(split - 5.);
            ui.painter().rect_filled(side, 4, palette(ui).bar);
            ui.painter()
                .vline(split, rect.y_range(), (1., palette(ui).line));
            let mut sidebar = ui.new_child(UiBuilder::new().id_salt("folders").max_rect(side));
            state.sidebar(&mut sidebar, data, &mut action);
            rect = rect.with_min_x(split + 5.);
        }

        let mut list = ui.new_child(UiBuilder::new().id_salt("items").max_rect(rect));
        let mut rows = state.rows(data);
        state.list(&mut list, &mut rows, &mut action);
        state.footer(ui);

        let Some(action) = action else { return };

        match action {
            Action::Browse(folder) => {
                state.show_folder(folder);
                state.selection = Selection::folder(&state.folder);
            }
            Action::SelectAll => {
                state.selection = Selection::default();
                state.selection.locations = rows.iter().map(|(loc, _)| loc.clone()).collect();
                state.selection.anchor = rows.first().map(|(loc, _)| loc.clone());
            }
            Action::Open(target) => {
                let Some(loc) = state.selection.single() else {
                    return;
                };

                match data.item(loc) {
                    Some(Item::Link(link)) => {
                        *open = Some((link.url.clone(), target));
                    }
                    Some(Item::Folder { .. }) => state.show_folder(loc.clone()),
                    _ => {}
                }
            }
            Action::Edit => {
                if let Some(loc) = state.selection.single()
                    && let Some(item) = data.item(loc)
                    && !matches!(item, Item::Separator)
                {
                    state.edit(Some(loc.clone()), loc.split().0, item.clone());
                }
            }
            Action::Paste(folder) => {
                let Some(clipboard) = &state.clipboard else {
                    return;
                };

                let position = folder.child(data.entries(&folder).len());
                let mut changed = data.clone();
                let result = clipboard.place(&mut changed, position);
                self.finish_move(changed, result, true);
            }
            _ if state.selection.locations.is_empty() => {}
            Action::Move(position) => {
                let sources = state.selection.sources();
                let mut changed = data.clone();
                let result = Clipboard::Cut(sources).place(&mut changed, position);
                self.finish_move(changed, result, false);
            }
            Action::Remove => state.confirm_removal(state.selection.sources(), data),
            Action::Cut | Action::Copy => {
                let sources = state.selection.sources();
                let clipboard = if matches!(action, Action::Cut) {
                    Clipboard::Cut(sources)
                } else {
                    let items = sources.iter().filter_map(|loc| data.item(loc));
                    Clipboard::Copy(items.cloned().collect())
                };

                ui.ctx().copy_text(clipboard.text(data));
                state.clipboard = Some(clipboard);
                state.status = None;
            }
        }
    }

    fn finish_move(
        &mut self,
        data: Bookmarks,
        result: anyhow::Result<(Location, usize)>,
        paste: bool,
    ) {
        let (position, count) =
            match result.and_then(|placed| self.save_bookmarks(data).map(|_| placed)) {
                Ok(placed) => placed,
                Err(err) => {
                    self.bookmark_ui.status = Some(format!("{err:#}"));
                    return;
                }
            };

        let (folder, first) = position.split();
        let state = &mut self.bookmark_ui;
        let sidebar = state.selection.sidebar;
        if !state.collapsed.is_empty() {
            if !paste {
                state.relocate_folders(&state.selection.sources(), Some(&position));
            } else if let Some(Clipboard::Cut(sources)) = &mut state.clipboard {
                let sources = std::mem::take(sources);
                state.relocate_folders(&sources, Some(&position));
            }
        }

        state.reset_positions();
        if paste || sidebar || folder == state.folder || !state.search.trim().is_empty() {
            state.show_folder(folder);
            state.selection.locations = (first..first + count)
                .map(|i| state.folder.child(i))
                .collect();
            state.selection.anchor = Some(position);
            state.selection.reveal = paste || sidebar;
        } else {
            state.status = Some(format!(
                "Moved {count} to {}",
                folder.label(&self.bookmarks.data)
            ));
        }
    }
}
