mod columns;
mod editor;
mod manager;
mod picker;

use std::{collections::HashSet, fs, path::Path};

use anyhow::Result;
use eframe::egui::{
    self, Align, Align2, Color32, Context, FontId, Id, Key, LayerId, Layout, Modal, Order, Popup,
    PopupCloseBehavior, PopupKind, Pos2, Rect, RectAlign, Response, Sense, Ui, vec2,
};
use rfd::FileDialog;
use url::Url;

use super::{
    Browser, TabTarget,
    chrome::caption,
    icons::{self, Icon},
    menu::{folder_menu, menu_style},
};
use crate::{
    bookmarks::{Bookmark, Bookmarks, Item, Location, html},
    navigation::saved_url,
    profile::{BookmarksBar, write_atomic},
    ui::theme::palette,
};

struct Editor {
    original: Option<Location>,
    folder: Location,
    item: Item,
    page: bool,
    focus_name: bool,
}

struct Removal {
    locations: Vec<Location>,
    title: String,
    prompt: &'static str,
}

enum Transfer {
    Import,
    RestoreIcons,
    Export,
}

pub(super) fn bookmark_click(hit: &Response) -> Option<TabTarget> {
    TabTarget::for_click(hit, TabTarget::NewFromBookmark)
}

#[derive(Default)]
pub(super) struct BookmarkUi {
    pub manage: bool,
    pub star: Pos2,
    folder: Location,
    collapsed: HashSet<Location>,
    picker: picker::FolderPicker,
    search: String,
    sort: Option<columns::Sort>,
    selection: manager::Selection,
    clipboard: Option<manager::Clipboard>,
    context: Option<(Location, Pos2)>,
    editor: Option<Editor>,
    remove: Option<Removal>,
    transfer: Option<Transfer>,
    status: Option<String>,
}

impl BookmarkUi {
    pub fn is_open(&self) -> bool {
        self.manage || self.editing()
    }

    pub(super) fn editing(&self) -> bool {
        self.context.is_some() || self.editor.is_some() || self.remove.is_some()
    }

    pub(super) fn context_click(&mut self, hit: &Response, parent: &Location, index: usize) {
        if hit.secondary_clicked() {
            let pos = hit.interact_pointer_pos().unwrap_or(hit.rect.center());
            self.context = Some((parent.child(index), pos));
        }
    }

    fn new_bookmark(&mut self, parent: Location) {
        self.edit(None, parent, Item::Link(Bookmark::default()));
    }

    fn new_folder(&mut self, parent: Location) {
        let folder = Item::Folder {
            id: String::new(),
            title: String::new(),
            dates: Default::default(),
            children: Vec::new(),
        };
        self.edit(None, parent, folder);
    }

    fn edit(&mut self, original: Option<Location>, folder: Location, item: Item) -> &mut Editor {
        self.status = None;

        self.editor.insert(Editor {
            original,
            folder,
            item,
            page: false,
            focus_name: true,
        })
    }

    fn confirm_removal(&mut self, locations: Vec<Location>, data: &Bookmarks) {
        let (prompt, title) = if let [location] = locations.as_slice() {
            let Some(item) = data.item(location) else {
                return;
            };
            let prompt = match item {
                Item::Folder { .. } => "Remove folder and its contents?",
                Item::Link(_) => "Remove bookmark?",
                Item::Separator => "Remove separator?",
            };

            (prompt, item.name().to_owned())
        } else {
            (
                "Remove selected items?",
                format!("{} items, including all folder contents", locations.len()),
            )
        };

        self.remove = Some(Removal {
            locations,
            title,
            prompt,
        });
    }
}

impl Browser {
    pub(super) fn apply_synced_bookmarks(&mut self, data: Bookmarks) -> Result<()> {
        let mut collapsed = HashSet::new();
        let mut ids = HashSet::new();
        for loc in &self.bookmark_ui.collapsed {
            if let Some(Item::Folder { id, .. }) = self.bookmarks.data.item(loc) {
                ids.insert(id);
            } else if loc.depth() == 0 {
                collapsed.insert(loc.clone());
            }
        }

        let mut folder = self.bookmark_ui.folder.clone();
        let active = match self.bookmarks.data.item(&folder) {
            Some(Item::Folder { id, .. }) => {
                folder = Location::MENU;

                Some(id)
            }
            _ => None,
        };
        if active.is_some() || !ids.is_empty() {
            data.visit(|parent, items| {
                for (i, item) in items.iter().enumerate() {
                    let Item::Folder { id, .. } = item else {
                        continue;
                    };

                    if Some(id) == active {
                        folder = parent.child(i);
                    }
                    if ids.contains(id) {
                        collapsed.insert(parent.child(i));
                    }
                }
            });
        }

        self.bookmarks.save(data)?;
        self.bookmark_ui.folder = folder;
        self.bookmark_ui.collapsed = collapsed;
        self.bookmark_ui.reset_positions();
        self.suggestions = Default::default();

        Ok(())
    }

    fn save_bookmarks(&mut self, data: Bookmarks) -> Result<()> {
        self.bookmarks.save(data)?;
        self.sync.bookmarks_changed();

        Ok(())
    }

    pub(super) fn remember_favicon(&mut self, index: usize) {
        let tab = &mut self.tabs[index];
        let Some(icon) = &tab.favicon else { return };

        // A bookmark may redirect before its icon arrives.
        let requested = tab.pending_bookmark.take();
        let needs_icon = |link: &Bookmark| {
            (link.matches_url(&tab.url) || requested.as_ref() == Some(&link.url))
                && link.icon.as_ref().is_none_or(|old| old.png != icon.png)
        };

        if let Some(data) = self.bookmarks.data.with_updated_links(needs_icon, |link| {
            link.icon = Some(icon.clone());
        }) && let Err(err) = self.bookmarks.save(data)
        {
            self.error = Some(format!("Could not save bookmark icon. {err:#}"));
        }
    }

    pub(super) fn remember_page_title(&mut self, url: &str, title: &str) {
        let title = title.trim();
        if title.is_empty() || title == url {
            return;
        }

        if let Some(data) = self.bookmarks.data.with_updated_links(
            |link| link.page_title.is_empty() && link.matches_url(url),
            |link| link.page_title = title.chars().take(256).collect(),
        ) && let Err(err) = self.bookmarks.save(data)
        {
            self.error = Some(format!("Could not save bookmark page title. {err:#}"));
        }
    }

    pub(super) fn record_bookmark_access(&mut self, url: &str) {
        if !self.private
            && self.bookmarks.data.find(url).is_some()
            && let Err(err) = self.history.record_bookmark_access(url)
        {
            self.error = Some(format!("Could not save bookmark access. {err}"));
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
        self.record_bookmark_access(url.as_str());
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
                palette(ui).muted,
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
                ui.painter().rect_filled(r, 5, palette(ui).line);
            }
            item_icon(ui, item, r.left_center() + vec2(11., 0.));
            caption(
                ui,
                r.with_min_x(r.left() + 23.).with_max_x(r.right() - 6.),
                item.name(),
                palette(ui).ink,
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
            ui.ctx().move_to_top(ui.layer_id());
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
                state.confirm_removal(vec![location.clone()], &self.bookmarks.data);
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

        if !open {
            Popup::close_all(ctx);
        }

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

        if self.bookmark_ui.manage {
            let id = Id::unique("manage_bookmarks");
            let layer = LayerId::new(Order::Middle, id);
            let bounds = ctx.content_rect().shrink(6.);
            let initial = (bounds.size() * 0.92).min(vec2(1080., 720.));
            let popup = Popup::is_any_open(ctx);
            let was_top = ctx.memory(|m| m.top_modal_layer() == Some(layer));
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
            let dismissed = was_top
                && !popup
                && (window.is_some_and(|w| w.response.clicked_elsewhere())
                    || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)));

            if !open || dismissed {
                self.bookmark_ui = BookmarkUi::default();
            }
        }

        if let Some(editor) = self.bookmark_ui.editor.take() {
            self.bookmark_editor(ctx, editor);
        } else if let Some(removal) = self.bookmark_ui.remove.take() {
            let modal = Modal::new(Id::unique("remove_bookmark")).show(ctx, |ui| {
                ui.set_width(340.);
                ui.heading(removal.prompt);
                ui.add(egui::Label::new(&removal.title).truncate());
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
                let folder = data.remove_items(&removal.locations, self.bookmark_ui.folder.clone());
                if let Err(err) = self.save_bookmarks(data) {
                    let message = format!("Could not save bookmarks. {err:#}");
                    if self.bookmark_ui.manage {
                        self.bookmark_ui.status = Some(message);
                    } else {
                        self.error = Some(message);
                    }
                } else if self.bookmark_ui.manage {
                    self.bookmark_ui.relocate_folders(&removal.locations, None);
                    self.bookmark_ui.folder = folder;
                    self.bookmark_ui.reset_positions();
                    self.bookmark_ui.status = None;
                }
            } else if !modal.should_close() {
                self.bookmark_ui.remove = Some(removal);
            }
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
            let count = data.restore_metadata(&source);
            self.bookmarks.save(data)?;

            format!("Restored {count} bookmark icons.")
        } else {
            let message = html::import(&file, &mut data)?;
            self.save_bookmarks(data)?;

            message
        };
        self.bookmark_ui.search.clear();
        self.bookmark_ui.selection = Default::default();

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
                item.name().to_owned(),
                FontId::proportional(13.),
                palette(ui).ink,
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

fn item_icon(ui: &Ui, item: &Item, center: Pos2) {
    let Item::Link(link) = item else {
        icons::draw(ui.painter(), center, Icon::Folder, palette(ui).muted, 0.8);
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
        icons::draw(ui.painter(), center, Icon::Globe, palette(ui).muted, 0.8);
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
