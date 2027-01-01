use anyhow::Result;
use eframe::egui::{
    Align, Align2, Area, Button, Color32, Context, Frame, Id, Key, Label, Layout, Margin, Modal,
    Order, Popup, RichText, Sense, StrokeKind, TextEdit, Ui, text::CCursorRange, vec2,
};

use super::{Bookmark, BookmarkUi, Bookmarks, Browser, Editor, Item, Location};
use crate::{
    navigation::{SearchSettings, destination, same_site, saved_url},
    ui::theme::{PRIMARY, palette},
};

enum Action {
    Save,
    Remove(Location),
}

impl Browser {
    pub(in crate::ui) fn bookmark(&mut self, ctx: &Context) {
        if self.bookmark_ui.manager_prompt {
            self.bookmark_ui.open_manager(ctx);
            return;
        }

        let tab = &self.tabs[self.active];
        if tab.url.is_empty() || tab.is_settings() {
            return;
        }

        let data = &self.bookmarks.data;
        let original = data.find(&tab.url);
        let (folder, link) = if let Some(location) = &original {
            let link = data.link(location).expect("find returns a bookmark");

            (location.split().0, link.clone())
        } else {
            if !saved_url(&tab.url).is_ok_and(|url| url == tab.url) {
                self.error = Some("This address cannot be saved.".into());
                return;
            }

            let link = Bookmark {
                name: tab.label().chars().take(120).collect(),
                page_title: if tab.title == tab.url {
                    String::new()
                } else {
                    tab.title.trim().to_owned()
                },
                url: tab.url.clone(),
                icon: tab.favicon.clone(),
                ..Default::default()
            };

            (Location::BAR, link)
        };

        let editor = self.bookmark_ui.edit(original, folder, Item::Link(link));
        editor.page = true;
    }

    pub(super) fn bookmark_editor(&mut self, ctx: &Context, mut editor: Editor) {
        let id = Id::unique(("edit_bookmark", editor.page));
        let mut modal = Modal::new(id);
        if editor.page {
            let area = Area::new(id)
                .order(Order::Foreground)
                .sense(Sense::hover())
                .pivot(Align2::RIGHT_TOP)
                .fixed_pos(self.bookmark_ui.star + vec2(0., 6.));
            modal = modal.area(area).backdrop_color(Color32::TRANSPARENT);
        }

        let colors = crate::ui::theme::for_theme(ctx.theme());
        let frame = Frame::popup(&ctx.global_style())
            .fill(colors.surface)
            .stroke((1., colors.line))
            .corner_radius(11.)
            .inner_margin(14);
        let response = modal.frame(frame).show(ctx, |ui| {
            editor.show(
                ui,
                &self.bookmarks.data,
                &self.preferences.data.search,
                &mut self.bookmark_ui,
            )
        });
        let close = response.should_close();
        if let Some(action) = response.inner {
            match self.apply_edit(&editor, action) {
                Ok(()) => {
                    self.bookmark_ui.status = None;
                    return;
                }
                Err(err) => self.bookmark_ui.status = Some(format!("{err:#}")),
            }
        }

        if !close {
            self.bookmark_ui.editor = Some(editor);
        }
    }

    fn apply_edit(&mut self, editor: &Editor, action: Action) -> Result<()> {
        if let Action::Remove(location) = action {
            return self.remove_bookmarks(&[location]);
        }

        let mut data = self.bookmarks.data.clone();
        let mut item = editor.item.clone();
        if let Item::Link(link) = &mut item {
            if !editor.page {
                link.url = destination(&link.url, Some(&self.preferences.data.search))?;
            }

            // Metadata may have arrived while the editor was open.
            if let Some(old) = editor
                .original
                .as_ref()
                .and_then(|location| data.link(location))
            {
                if old.matches_url(&link.url) {
                    link.page_title.clone_from(&old.page_title);
                    link.icon.clone_from(&old.icon);
                } else {
                    link.page_title.clear();
                    if !same_site(&old.url, &link.url) {
                        link.icon = None;
                    }
                }
            } else if editor.page {
                let tab = &self.tabs[self.active];
                if tab.url == link.url {
                    link.icon.clone_from(&tab.favicon);
                    if tab.title != tab.url {
                        link.page_title = tab.title.trim().to_owned();
                    }
                }
            }
        }

        let folder = data.put(editor.original.as_ref(), editor.folder.clone(), item)?;
        self.save_bookmarks(data)?;

        let state = &mut self.bookmark_ui;
        if let Some(original) = &editor.original
            && original.split().0 != editor.folder
        {
            let last = folder.child(self.bookmarks.data.entries(&folder).len() - 1);
            let sources = std::slice::from_ref(original);
            state.relocate_folders(sources, Some(&last));
            if let Some(moved) = state.folder.clone().relocated(sources, Some(&last))
                && moved != state.folder
            {
                state.folder = moved;
                state.layout.restore_items = true;
            }

            state.reset_positions();
        }

        if state.manager_prompt {
            state.show_folder(folder);
        }

        Ok(())
    }
}

impl Editor {
    fn show(
        &mut self,
        ui: &mut Ui,
        data: &Bookmarks,
        search: &SearchSettings,
        state: &mut BookmarkUi,
    ) -> Option<Action> {
        fn field(ui: &mut Ui, label: &str, value: &mut String, focus: bool) {
            ui.colored_label(palette(ui).muted, label);
            let mut edit = TextEdit::singleline(value)
                .id_salt(label)
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(8, 6))
                .text_color(palette(ui).ink)
                .show(ui);
            if focus {
                edit.response.request_focus();
                edit.state
                    .cursor
                    .set_char_range(Some(CCursorRange::select_all_str(value)));
                edit.state.store(ui.ctx(), edit.response.id);
            }

            if !edit.response.has_focus() {
                ui.painter().rect_stroke(
                    edit.response.rect,
                    6.,
                    (1., palette(ui).line),
                    StrokeKind::Inside,
                );
            }
        }

        ui.set_width(360.);
        ui.spacing_mut().item_spacing.y = 6.;
        ui.spacing_mut().button_padding = vec2(12., 6.);
        let new = self.original.is_none();
        let (heading, name, url) = match &mut self.item {
            Item::Link(link) => (
                if new { "Add bookmark" } else { "Edit bookmark" },
                &mut link.name,
                (!self.page).then_some(&mut link.url),
            ),
            Item::Folder { title, .. } => {
                (if new { "New folder" } else { "Edit folder" }, title, None)
            }
            Item::Separator => unreachable!(),
        };
        ui.label(
            RichText::new(heading)
                .size(16.)
                .strong()
                .color(palette(ui).ink),
        );
        let opening = std::mem::take(&mut self.focus_name);
        field(ui, "Name", name, opening);

        let mut valid = !name.trim().is_empty();
        if let Some(url) = url {
            field(ui, "Address", url, false);
            valid &= destination(url, Some(search)).is_ok();
        }

        ui.colored_label(palette(ui).muted, "Folder");
        let picking = Popup::is_any_open(ui.ctx());
        state.picker.show(
            ui,
            data,
            &mut self.folder,
            self.original.as_ref(),
            ui.available_width(),
        );
        if let Some(message) = &state.status {
            let error = RichText::new(message).color(ui.visuals().error_fg_color);
            ui.add(Label::new(error).truncate());
        }

        ui.add_space(4.);
        let enter = !opening
            && !picking
            && !Popup::is_any_open(ui.ctx())
            && ui.input(|i| i.key_pressed(Key::Enter));

        ui.horizontal(|ui| {
            if self.page
                && let Some(original) = &self.original
            {
                let remove = RichText::new("Remove").color(palette(ui).error);
                if ui.button(remove).clicked() {
                    return Some(Action::Remove(original.clone()));
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let save = Button::new(RichText::new("Save").strong().color(Color32::WHITE))
                    .fill(PRIMARY)
                    .min_size(vec2(76., 28.));
                let clicked = ui.add_enabled(valid, save).clicked();
                if ui.button("Cancel").clicked() {
                    ui.close();
                    return None;
                }

                (valid && (clicked || enter)).then_some(Action::Save)
            })
            .inner
        })
        .inner
    }
}
