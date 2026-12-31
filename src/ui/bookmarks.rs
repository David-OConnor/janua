use std::{fs, path::Path};

use anyhow::Result;
use eframe::egui::{
    self, Align, Align2, Button, Color32, ComboBox, Context, CursorIcon, FontId, Id, Key, LayerId,
    Layout, Modal, Order, Popup, PopupCloseBehavior, PopupKind, Pos2, Rect, RectAlign, Response,
    ScrollArea, Sense, TextEdit, Ui, vec2,
};
use rfd::FileDialog;
use url::Url;

use super::{
    Browser, TabTarget,
    chrome::{INK, LINE, MUTED, caption, caption_at_size},
    icons::{self, Icon},
    menu::{folder_menu, menu_style},
};
use crate::{
    bookmarks::{Bookmark, Bookmarks, Item, Location, html},
    navigation::{SearchSettings, destination, same_site, saved_url},
    profile::{BookmarksBar, write_atomic},
};

struct Editor {
    original: Option<Location>,
    folder: Location,
    item: Item,
}

enum Transfer {
    Import,
    RestoreIcons,
    Export,
}

pub(super) fn bookmark_click(hit: &Response) -> Option<TabTarget> {
    if hit.middle_clicked() || (hit.clicked() && hit.ctx.input(|i| i.modifiers.command)) {
        return Some(TabTarget::NewFromBookmark);
    }

    hit.clicked().then_some(TabTarget::Current)
}

#[derive(Default)]
pub(super) struct BookmarkUi {
    pub manage: bool,
    folder: Location,
    search: String,
    context: Option<(Location, Pos2)>,
    editor: Option<Editor>,
    remove: Option<(Location, String, &'static str)>,
    transfer: Option<Transfer>,
    status: Option<String>,
}

impl BookmarkUi {
    pub fn is_open(&self) -> bool {
        self.manage || self.context.is_some() || self.editor.is_some() || self.remove.is_some()
    }

    pub(super) fn context_click(&mut self, hit: &Response, parent: &Location, index: usize) {
        if hit.secondary_clicked() {
            Popup::close_all(&hit.ctx);
            let pos = hit.interact_pointer_pos().unwrap_or(hit.rect.center());
            self.context = Some((parent.child(index), pos));
        }
    }

    fn new_folder(&mut self, parent: Location) {
        let folder = Item::Folder {
            title: String::new(),
            children: Vec::new(),
        };
        self.edit(None, parent, folder);
    }

    fn edit(&mut self, original: Option<Location>, folder: Location, item: Item) {
        self.status = None;
        self.editor = Some(Editor {
            original,
            folder,
            item,
        });
    }

    fn confirm_removal(&mut self, location: Location, item: &Item) {
        let prompt = match item {
            Item::Folder { .. } => "Remove folder and its contents?",
            Item::Link(_) => "Remove bookmark?",
            Item::Separator => "Remove separator?",
        };

        self.remove = Some((location, item.title().to_owned(), prompt));
    }

    fn folder_controls(&mut self, ui: &mut Ui, data: &Bookmarks) {
        ui.horizontal(|ui| {
            let width = ui.available_width() - 184.;
            if folder_picker(ui, data, &mut self.folder, None, width) {
                self.search.clear();
            }

            if ui.button("New bookmark").clicked() {
                let item = Item::Link(Bookmark {
                    title: String::new(),
                    url: String::new(),
                    icon: None,
                });
                self.edit(None, self.folder.clone(), item);
            }
            if ui.button("New folder").clicked() {
                self.new_folder(self.folder.clone());
            }
        });
    }
}

impl Browser {
    pub(super) fn remember_favicon(&mut self, index: usize) {
        let tab = &mut self.tabs[index];
        let Some(icon) = &tab.favicon else { return };

        // A bookmark may redirect before its icon arrives.
        let requested = tab.pending_bookmark.take();
        let needs_icon = |link: &Bookmark| {
            (link.url == tab.url || requested.as_ref() == Some(&link.url))
                && link.icon.as_ref().is_none_or(|old| old.png != icon.png)
        };

        let mut changed = false;
        self.bookmarks.data.visit(|_, items| {
            changed |= items
                .iter()
                .any(|item| matches!(item, Item::Link(link) if needs_icon(link)));
        });

        if !changed {
            return;
        }

        let mut data = self.bookmarks.data.clone();
        data.update_icons(|link| needs_icon(link).then(|| icon.clone()));
        if let Err(err) = self.bookmarks.save(data) {
            self.error = Some(format!("Could not save bookmark icon. {err:#}"));
        }
    }

    pub(super) fn bookmark(&mut self) {
        let tab = &self.tabs[self.active];
        if tab.url.is_empty() || tab.is_settings() {
            return;
        }

        let mut bookmarks = self.bookmarks.data.clone();
        if let Some(location) = bookmarks.find(&tab.url) {
            bookmarks.remove(&location);
        } else if saved_url(&tab.url).is_ok_and(|url| url == tab.url) {
            bookmarks.bar.push(Item::Link(Bookmark {
                title: tab.label().chars().take(120).collect(),
                url: tab.url.clone(),
                icon: tab.favicon.clone(),
            }));
        } else {
            self.error = Some("This address cannot be saved.".into());
            return;
        }

        if let Err(err) = self.bookmarks.save(bookmarks) {
            self.error = Some(format!("Could not save bookmarks. {err:#}"));
        }
    }

    pub(super) fn open_bookmark(&mut self, ctx: &Context, url: &str, target: TabTarget) {
        if let Some(index) = self.navigate_url(ctx, url, target)
            && self.tabs[index].url == url
        {
            self.tabs[index].pending_bookmark = Some(url.to_owned());
        }
    }

    fn open_bookmark_window(&mut self, ctx: &Context, url: &str, private: bool) -> Result<()> {
        if private {
            return super::window::open_private(url);
        }

        let url = Url::parse(&saved_url(url)?)?;
        self.engine(ctx)
            .open_window(url, None, ctx.pixels_per_point());

        Ok(())
    }

    pub(super) fn bookmark_strip(&mut self, ui: &mut Ui, rect: Rect) {
        let items = &self.bookmarks.data.bar;
        if items.is_empty() {
            ui.painter().text(
                rect.left_center() + vec2(14., -2.),
                Align2::LEFT_CENTER,
                "Press Ctrl+D to add a bookmark",
                FontId::proportional(12.),
                MUTED,
            );
            return;
        }

        let (visible, overflow) = bar_layout(ui, rect, items);
        let menu_top = rect.bottom();
        let mut open = None;
        for (i, &r) in visible.iter().enumerate() {
            let item = &items[i];
            let tooltip = match item {
                Item::Link(link) => &link.url,
                Item::Folder { title, .. } => title,
                Item::Separator => {
                    ui.painter().vline(
                        r.center().x,
                        r.y_range(),
                        ui.visuals().widgets.noninteractive.bg_stroke,
                    );
                    continue;
                }
            };

            let response = ui.interact(r, ui.scope_id().with(("bookmark", i)), Sense::click());
            if response.hovered() {
                ui.painter().rect_filled(r, 5, LINE);
            }
            item_icon(ui, item, r.left_center() + vec2(11., 0.));
            caption(
                ui,
                r.with_min_x(r.left() + 23.).with_max_x(r.right() - 6.),
                item.title(),
                INK,
            );

            match item {
                Item::Link(link) => {
                    if let Some(target) = bookmark_click(&response) {
                        open = Some((link.url.clone(), target));
                    }
                }
                Item::Folder { children, .. } => {
                    Popup::menu(&response)
                        .id(response.id.with("folder"))
                        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                        .style(menu_style)
                        .show(|ui| {
                            folder_menu(
                                ui,
                                children,
                                &Location::BAR.child(i),
                                0,
                                menu_top,
                                &mut self.bookmark_ui,
                                &mut open,
                            );
                        });
                }
                _ => {}
            }

            self.bookmark_ui.context_click(&response, &Location::BAR, i);
            response.on_hover_text(tooltip);
        }

        if let Some(rect) = overflow {
            let hit = icons::button(ui, rect, Icon::Overflow, "More bookmarks", true);
            Popup::menu(&hit)
                .align(RectAlign::BOTTOM_END)
                .gap(3.)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .style(menu_style)
                .show(|ui| {
                    let hidden = skip_separators(&items[visible.len()..]);
                    folder_menu(
                        ui,
                        hidden,
                        &Location::BAR,
                        items.len() - hidden.len(),
                        menu_top,
                        &mut self.bookmark_ui,
                        &mut open,
                    );
                });
        }

        if let Some((url, target)) = open {
            self.open_bookmark(ui.ctx(), &url, target);
        }
    }

    fn bookmark_context_menu(&mut self, ui: &Ui, location: Location, pos: Pos2) {
        let Some(item) = self.bookmarks.data.item(&location) else {
            return;
        };

        let ctx = ui.ctx();
        let mut open = true;
        let mut tab = None;
        let mut window = None;
        let mut visibility = None;
        let prefs = &self.preferences.data;
        let state = &mut self.bookmark_ui;
        Popup::new(
            Id::unique("bookmark_context"),
            ctx.clone(),
            pos,
            ui.layer_id(),
        )
        .kind(PopupKind::Menu)
        .layout(Layout::top_down_justified(Align::Min))
        .style(menu_style)
        .open_bool(&mut open)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(190.);
            if let Item::Link(link) = item {
                if ui.button("Open in New Tab").clicked() {
                    tab = Some(link.url.clone());
                    ui.close();
                }
                if ui.button("Open in New Window").clicked() {
                    window = Some((link.url.clone(), false));
                    ui.close();
                }
                if ui.button("Open in Private Window").clicked() {
                    window = Some((link.url.clone(), true));
                    ui.close();
                }
                ui.separator();
            }

            if ui.button("Edit…").clicked() {
                state.edit(Some(location.clone()), location.split().0, item.clone());
                ui.close();
            }
            if let Item::Link(link) = item
                && ui.button("Copy Link").clicked()
            {
                ctx.copy_text(link.url.clone());
                ui.close();
            }
            if ui.button("Delete").clicked() {
                state.confirm_removal(location.clone(), item);
                ui.close();
            }
            ui.separator();
            if ui.button("New Folder…").clicked() {
                let folder = match item {
                    Item::Folder { .. } => location.clone(),
                    _ => location.split().0,
                };
                state.new_folder(folder);
                ui.close();
            }
            ui.separator();
            ui.menu_button("Show Bookmarks Bar", |ui| {
                for (label, mode) in [
                    ("Always", BookmarksBar::Always),
                    ("Only on New Tab", BookmarksBar::NewTab),
                    ("Never", BookmarksBar::Never),
                ] {
                    if ui.radio(prefs.bookmarks_bar == mode, label).clicked() {
                        visibility = Some(mode);
                        ui.close();
                    }
                }
            });
        });

        if let Some(mode) = visibility {
            let mut prefs = prefs.clone();
            prefs.bookmarks_bar = mode;
            self.save_preferences(prefs);
        } else if let Some(url) = tab {
            self.open_bookmark(ctx, &url, TabTarget::NewFromBookmark);
        } else if let Some((url, private)) = window {
            if let Err(err) = self.open_bookmark_window(ctx, &url, private) {
                self.error = Some(format!("Could not open window. {err:#}"));
            }
        } else if open {
            state.context = Some((location, pos));
        }
    }

    pub(super) fn bookmark_dialogs(&mut self, ui: &Ui) {
        let ctx = ui.ctx();
        if let Some((location, pos)) = self.bookmark_ui.context.take() {
            self.bookmark_context_menu(ui, location, pos);
            return;
        }

        if let Some(mut editor) = self.bookmark_ui.editor.take() {
            let modal = Modal::new(Id::unique("edit_bookmark")).show(ctx, |ui| {
                editor.show(
                    ui,
                    &self.bookmarks.data,
                    &self.preferences.data.search,
                    self.bookmark_ui.status.as_deref(),
                )
            });

            if modal.inner {
                let mut data = self.bookmarks.data.clone();
                let result = data
                    .put(
                        editor.original.as_ref(),
                        editor.folder.clone(),
                        editor.item.clone(),
                    )
                    .and_then(|folder| self.bookmarks.save(data).map(|_| folder));
                match result {
                    Ok(folder) => {
                        if self.bookmark_ui.manage {
                            self.bookmark_ui.folder = folder;
                            self.bookmark_ui.search.clear();
                        }
                        self.bookmark_ui.status = None;
                        return;
                    }
                    Err(err) => self.bookmark_ui.status = Some(format!("{err:#}")),
                }
            }

            if !modal.should_close() {
                self.bookmark_ui.editor = Some(editor);
            }
        } else if let Some((location, title, prompt)) = self.bookmark_ui.remove.take() {
            let modal = Modal::new(Id::unique("remove_bookmark")).show(ctx, |ui| {
                ui.set_width(340.);
                ui.heading(prompt);
                ui.add(egui::Label::new(&title).truncate());
                ui.horizontal(|ui| {
                    if ui.button("Cancel").clicked() {
                        ui.close();
                    }

                    ui.button("Remove").clicked()
                })
                .inner
            });

            if modal.inner {
                let mut data = self.bookmarks.data.clone();
                data.remove(&location);
                if let Err(err) = self.bookmarks.save(data) {
                    let message = format!("Could not save bookmarks. {err:#}");
                    if self.bookmark_ui.manage {
                        self.bookmark_ui.status = Some(message);
                    } else {
                        self.error = Some(message);
                    }
                } else if self.bookmark_ui.manage {
                    self.bookmark_ui.folder = location.split().0;
                }
            } else if !modal.should_close() {
                self.bookmark_ui.remove = Some((location, title, prompt));
            }
        } else if self.bookmark_ui.manage {
            let id = Id::unique("manage_bookmarks");
            let layer = LayerId::new(Order::Middle, id);
            let bounds = ctx.content_rect().shrink(6.);
            let initial = (bounds.size() * 0.92).min(vec2(1080., 720.));
            let popup = Popup::is_any_open(ctx);
            let was_open = ctx.memory(|m| m.top_modal_layer() == Some(layer));
            ctx.memory_mut(|m| m.set_modal_layer(layer));
            ui.painter()
                .rect_filled(ctx.content_rect(), 0, Color32::from_black_alpha(80));

            let mut open = true;
            let window =
                egui::Window::new(egui::RichText::new("Manage bookmarks").size(14.).strong())
                    .id(id)
                    .open(&mut open)
                    .collapsible(false)
                    .resizable(true)
                    .default_rect(Rect::from_center_size(bounds.center(), initial))
                    .min_size(vec2(438., 220.).min(bounds.size()))
                    .constrain_to(bounds)
                    .show(ctx, |ui| self.manager(ui));
            let dismissed = was_open
                && !popup
                && (window.is_some_and(|w| w.response.clicked_elsewhere())
                    || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)));

            if !open || dismissed {
                self.bookmark_ui = BookmarkUi::default();
            }
        }
    }

    fn manager(&mut self, ui: &mut Ui) {
        ui.style_mut().override_font_id = Some(FontId::proportional(12.));
        ui.spacing_mut().item_spacing = vec2(4., 2.);
        ui.spacing_mut().button_padding = vec2(5., 1.);
        ui.spacing_mut().interact_size.y = 20.;

        ui.horizontal(|ui| {
            if ui.button("Import HTML…").clicked() {
                self.bookmark_ui.transfer = Some(Transfer::Import);
            }
            if ui.button("Export HTML…").clicked() {
                self.bookmark_ui.transfer = Some(Transfer::Export);
            }
            if ui
                .button("Restore icons…")
                .on_hover_text(
                    "Fill missing icons from a bookmarks HTML file without adding bookmarks",
                )
                .clicked()
            {
                self.bookmark_ui.transfer = Some(Transfer::RestoreIcons);
            }
            ui.add(
                TextEdit::singleline(&mut self.bookmark_ui.search)
                    .hint_text("Search all bookmarks")
                    .desired_width(f32::INFINITY),
            );
        });

        let state = &mut self.bookmark_ui;
        let data = &self.bookmarks.data;
        state.folder_controls(ui, data);
        ui.separator();

        let query = state.search.trim().to_lowercase();
        let mut rows = Vec::new();
        data.visit(|parent, items| {
            if query.is_empty() && parent != &state.folder {
                return;
            }

            for (i, item) in items.iter().enumerate() {
                if query.is_empty()
                    || item.title().to_lowercase().contains(&query)
                    || matches!(item, Item::Link(link) if link.url.to_lowercase().contains(&query))
                {
                    rows.push((parent.child(i), item, items.len()));
                }
            }
        });

        let mut open = None;
        let mut reorder = None;
        let status_height = if state.status.is_some() {
            ui.spacing().interact_size.y + ui.spacing().item_spacing.y
        } else {
            0.
        };
        let height = (ui.available_height() - status_height).max(30.);
        ScrollArea::vertical()
            .id_salt((&state.folder, query.is_empty()))
            .auto_shrink([false, false])
            .max_height(height)
            .show_rows(ui, 20., rows.len().max(1), |ui, range| {
                if rows.is_empty() {
                    ui.weak(if query.is_empty() {
                        "This folder is empty."
                    } else {
                        "No matching bookmarks."
                    });
                    return;
                }

                for row in range {
                    let (loc, item, count) = &rows[row];
                    let (parent, index) = loc.split();
                    ui.horizontal(|ui| {
                        let hit = item_button(ui, item, row);
                        if let Some(target) = bookmark_click(&hit) {
                            match item {
                                Item::Link(link) => {
                                    open = Some((link.url.clone(), target));
                                }
                                Item::Folder { .. } => {
                                    state.folder = loc.clone();
                                    state.search.clear();
                                }
                                Item::Separator => {}
                            }
                        }

                        if move_button(ui, Icon::Up, "Move up", index > 0) {
                            reorder = Some((parent.clone(), index, index - 1));
                        }
                        if move_button(ui, Icon::Down, "Move down", index + 1 < *count) {
                            reorder = Some((parent.clone(), index, index + 1));
                        }
                        if ui
                            .add_enabled(!matches!(item, Item::Separator), Button::new("Edit"))
                            .clicked()
                        {
                            state.edit(Some(loc.clone()), parent, (*item).clone());
                        }
                        if ui.button("Remove").clicked() {
                            state.confirm_removal(loc.clone(), item);
                        }
                    });
                }
            });

        if let Some(message) = &state.status {
            ui.add(egui::Label::new(message).truncate())
                .on_hover_text(message);
        }
        if let Some((parent, from, to)) = reorder {
            let mut data = data.clone();
            data.entries_mut(&parent).swap(from, to);
            if let Err(err) = self.bookmarks.save(data) {
                state.status = Some(format!("{err:#}"));
            } else {
                state.folder = parent;
            }
        }
        if let Some((url, target)) = open {
            ui.close();
            self.open_bookmark(ui.ctx(), &url, target);
        }
    }

    pub(super) fn bookmark_file_dialog(&mut self, frame: &eframe::Frame) {
        let Some(transfer) = self.bookmark_ui.transfer.take() else {
            return;
        };

        let dialog = FileDialog::new()
            .set_parent(frame)
            .add_filter("Bookmarks HTML", &["html", "htm"]);
        let path = match transfer {
            Transfer::Import => dialog.set_title("Import bookmarks").pick_file(),
            Transfer::RestoreIcons => dialog
                .set_title("Restore missing icons from bookmarks HTML")
                .pick_file(),
            Transfer::Export => dialog
                .set_title("Export bookmarks")
                .set_file_name("bookmarks.html")
                .save_file(),
        };
        let Some(path) = path else {
            return;
        };

        let result = match transfer {
            Transfer::Import => self.import_bookmarks(&path, false),
            Transfer::RestoreIcons => self.import_bookmarks(&path, true),
            Transfer::Export => write_atomic(&path, html::export(&self.bookmarks.data).as_bytes())
                .map(|_| format!("Exported bookmarks to {}", path.display())),
        };

        self.bookmark_ui.status =
            Some(result.unwrap_or_else(|err| format!("Bookmark transfer failed. {err:#}")));
    }

    fn import_bookmarks(&mut self, path: &Path, icons_only: bool) -> Result<String> {
        let mut data = self.bookmarks.data.clone();
        let file = fs::read_to_string(path)?;
        let message = if icons_only {
            let mut source = Bookmarks::default();
            html::import(&file, &mut source)?;
            let count = data.restore_icons(&source);

            format!("Restored {count} bookmark icons.")
        } else {
            html::import(&file, &mut data)?
        };
        self.bookmarks.save(data)?;
        self.bookmark_ui.search.clear();

        Ok(message)
    }
}

fn skip_separators(mut items: &[Item]) -> &[Item] {
    while let [Item::Separator, rest @ ..] = items {
        items = rest;
    }

    items
}

fn bar_layout(ui: &Ui, rect: Rect, items: &[Item]) -> (Vec<Rect>, Option<Rect>) {
    const GAP: f32 = 4.;

    let bar = rect.shrink2(vec2(9., 3.));
    let mut visible = Vec::new();
    let mut x = bar.left();
    for item in items {
        let width = if matches!(item, Item::Separator) {
            6.
        } else {
            let text = ui.painter().layout_no_wrap(
                item.title().to_owned(),
                FontId::proportional(13.),
                INK,
            );

            text.size().x.min(158.) + 30.
        };

        if x + width > bar.right() {
            if skip_separators(&items[visible.len()..]).is_empty() {
                break;
            }

            // Reserve the button only once we know the full row won't fit.
            let button = bar.with_min_x(bar.right() - 26.);
            visible.retain(|r: &Rect| r.right() + GAP <= button.left());

            return (visible, Some(button));
        }

        visible.push(bar.with_min_x(x).with_max_x(x + width));
        x += width + GAP;
    }

    (visible, None)
}

fn move_button(ui: &mut Ui, icon: Icon, hint: &str, enabled: bool) -> bool {
    let hit = ui
        .add_enabled(enabled, Button::new("").min_size(vec2(20., 18.)))
        .on_hover_text(hint);
    let color = if enabled {
        INK
    } else {
        MUTED.gamma_multiply(0.4)
    };
    icons::draw(ui.painter(), hit.rect.center(), icon, color, 0.9);

    hit.clicked()
}

fn item_icon(ui: &Ui, item: &Item, center: Pos2) {
    let Item::Link(link) = item else {
        icons::draw(ui.painter(), center, Icon::Folder, MUTED, 0.8);
        return;
    };

    let rect = Rect::from_center_size(center, vec2(16., 16.));
    if let Some(texture) = link.icon.as_ref().and_then(|icon| icon.texture(ui.ctx())) {
        ui.painter().image(
            texture.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
            Color32::WHITE,
        );
        return;
    }

    let url = Url::parse(&link.url).ok();
    let Some(host) = url.as_ref().and_then(Url::host_str) else {
        icons::draw(ui.painter(), center, Icon::Globe, MUTED, 0.8);
        return;
    };

    let host = host.strip_prefix("www.").unwrap_or(host);
    let hue = (egui::Id::unique(host).value() % 360) as f32 / 360.;
    let fill = egui::ecolor::Hsva::new(hue, 0.65, 0.34, 1.);
    let initial = host.chars().next().unwrap_or('?').to_ascii_uppercase();
    ui.painter().rect_filled(rect, 4., fill);
    ui.painter().text(
        center,
        Align2::CENTER_CENTER,
        initial,
        FontId::proportional(12.),
        Color32::WHITE,
    );
}

fn item_button(ui: &mut Ui, item: &Item, row: usize) -> Response {
    let (r, hit) = ui.allocate_exact_size(
        vec2((ui.available_width() - 154.).max(32.), 20.),
        Sense::click(),
    );
    if matches!(item, Item::Separator) {
        ui.painter()
            .hline(r.shrink(6.).x_range(), r.center().y, (1., LINE));
        return hit;
    }

    if hit.hovered() {
        ui.painter().rect_filled(r, 3, LINE);
    } else if row % 2 == 1 {
        ui.painter().rect_filled(r, 3, Color32::from_black_alpha(6));
    }
    item_icon(ui, item, r.left_center() + vec2(11., 0.));
    let label = r.with_min_x(r.left() + 24.).with_max_x(r.right() - 5.);
    let hit = hit.on_hover_cursor(CursorIcon::PointingHand);

    if let Item::Link(link) = item {
        let split = label.left() + label.width() * 0.43;
        caption_at_size(ui, label.with_max_x(split - 8.), &link.title, INK, 12.);
        caption_at_size(ui, label.with_min_x(split), &link.url, MUTED, 12.);

        return hit.on_hover_text(format!("{}\n{}", link.title, link.url));
    }

    caption_at_size(ui, label, item.title(), INK, 12.);

    hit.on_hover_text(item.title())
}

fn folder_picker(
    ui: &mut Ui,
    data: &Bookmarks,
    folder: &mut Location,
    exclude: Option<&Location>,
    width: f32,
) -> bool {
    let mut changed = false;
    ComboBox::from_id_salt("folder")
        .width(width)
        .height((ui.ctx().content_rect().height() - 115.).clamp(96., 560.))
        .truncate()
        .selected_text(folder.label(data))
        .show_ui(ui, |ui| {
            data.visit(|candidate, _| {
                if !exclude.is_some_and(|loc| loc.contains(candidate)) {
                    changed |= ui
                        .selectable_value(folder, candidate.clone(), candidate.label(data))
                        .clicked();
                }
            });
        });

    changed
}

impl Editor {
    fn show(
        &mut self,
        ui: &mut Ui,
        data: &Bookmarks,
        search: &SearchSettings,
        status: Option<&str>,
    ) -> bool {
        ui.set_width(360.);
        ui.spacing_mut().item_spacing.y = 6.;
        let new = self.original.is_none();
        let (title, url) = match &mut self.item {
            Item::Link(link) => {
                ui.heading(if new { "New bookmark" } else { "Edit bookmark" });
                (&mut link.title, Some(&mut link.url))
            }
            Item::Folder { title, .. } => {
                ui.heading(if new { "New folder" } else { "Edit folder" });
                (title, None)
            }
            Item::Separator => unreachable!(),
        };
        ui.label("Name");
        ui.add(TextEdit::singleline(title).desired_width(f32::INFINITY));
        let mut valid = !title.trim().is_empty();
        if let Some(url) = url {
            ui.label("Address");
            ui.add(TextEdit::singleline(url).desired_width(f32::INFINITY));
            valid &= destination(url, Some(search)).is_ok();
        }
        ui.label("Folder");
        folder_picker(ui, data, &mut self.folder, self.original.as_ref(), 360.);
        if let Some(message) = status {
            ui.label(message);
        }

        let save = ui
            .horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    ui.close();
                }

                ui.add_enabled(valid, Button::new("Save")).clicked()
                    || (valid
                        && !Popup::is_any_open(ui.ctx())
                        && ui.input(|i| i.key_pressed(Key::Enter)))
            })
            .inner;

        if save
            && let Item::Link(link) = &mut self.item
            && let Ok(url) = destination(&link.url, Some(search))
        {
            if let Some(old) = self
                .original
                .as_ref()
                .and_then(|location| data.link(location))
                && !same_site(&old.url, &url)
            {
                link.icon = None;
            }

            link.url = url;
        }

        save
    }
}
