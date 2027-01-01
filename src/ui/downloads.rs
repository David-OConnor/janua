use std::{
    path::{Path, PathBuf},
    process::Command,
    thread,
};

use eframe::egui::{
    Align, Align2, Button, Color32, FontId, Frame, Id, Layout, Popup, PopupCloseBehavior, Rect,
    RectAlign, RichText, ScrollArea, Sense, Spinner, StrokeKind, Ui, vec2,
};
use rfd::FileDialog;

use super::{
    Browser,
    chrome::caption_at_size,
    icons::{self, Icon},
};
use crate::{
    engine::{Download, DownloadStatus, Engine},
    ui::theme::palette,
};

const ROW_HEIGHT: f32 = 64.;

enum DownloadAction<'a> {
    ShowInFolder(&'a Path),
    InstallExtension(&'a str),
}

pub(super) fn popup_id() -> Id {
    Id::unique("downloads")
}

pub(super) fn choose_path(frame: &eframe::Frame, file: &Path) -> Option<PathBuf> {
    let mut dialog = FileDialog::new().set_parent(frame).set_title("Save As");
    if let Some(name) = file.file_name() {
        dialog = dialog.set_file_name(name.to_string_lossy());
    }

    let directory = file.parent().filter(|p| p.is_absolute() && p.is_dir());
    if let Some(dir) = directory.map(Path::to_owned).or_else(dirs::download_dir) {
        dialog = dialog.set_directory(dir);
    }

    dialog.save_file()
}

fn size(bytes: u64) -> String {
    let (scale, unit) = match bytes {
        0..1_000 => return format!("{bytes} B"),
        1_000..1_000_000 => (1e3, "KB"),
        1_000_000..1_000_000_000 => (1e6, "MB"),
        1_000_000_000..1_000_000_000_000 => (1e9, "GB"),
        _ => (1e12, "TB"),
    };

    format!("{:.1} {unit}", bytes as f64 / scale)
}

fn show_in_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    let mut child = Command::new("explorer.exe")
        .arg("/select,")
        .arg(path)
        .spawn()?;

    #[cfg(target_os = "macos")]
    let mut child = Command::new("/usr/bin/open").arg("-R").arg(path).spawn()?;

    #[cfg(target_os = "linux")]
    let mut child = Command::new("xdg-open")
        .arg(
            path.parent()
                .ok_or_else(|| std::io::Error::other("No download directory"))?,
        )
        .spawn()?;

    thread::spawn(move || child.wait());

    Ok(())
}

impl Browser {
    pub(super) fn downloads_button(&mut self, ui: &mut Ui, rect: Rect) {
        if Popup::is_id_open(ui.ctx(), popup_id()) {
            ui.painter().rect_filled(rect, 6., palette(ui).line);
        }

        let button = icons::button(
            ui,
            rect,
            Icon::Downloads,
            command_key!("Downloads  ·  ", "J"),
            true,
        );
        let items = self
            .engine
            .as_ref()
            .map(Engine::downloads)
            .unwrap_or_default();
        if items.iter().rev().any(Download::is_active) {
            ui.painter()
                .circle_filled(rect.right_top() + vec2(-4., 4.), 3.5, palette(ui).blue);
        }

        let frame = Frame::popup(ui.style())
            .fill(palette(ui).surface)
            .stroke((1., palette(ui).line))
            .corner_radius(11.)
            .inner_margin(14);
        Popup::from_toggle_button_response(&button)
            .id(popup_id())
            .align(RectAlign::BOTTOM_END)
            .gap(6.)
            .frame(frame)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(350.);
                ui.spacing_mut().item_spacing.y = 0.;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Downloads")
                            .size(16.)
                            .strong()
                            .color(palette(ui).ink),
                    );
                    if let Some(engine) = &self.engine
                        && items.iter().any(|d| !d.is_active())
                    {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let clear = Button::new(
                                RichText::new("Clear finished").color(palette(ui).blue),
                            )
                            .frame(false);
                            if ui.add(clear).clicked() {
                                engine.clear_finished_downloads();
                            }
                        });
                    }
                });
                ui.add_space(8.);

                if let Some(action) = download_list(ui, items)
                    && let Some(engine) = &self.engine
                {
                    match action {
                        DownloadAction::ShowInFolder(path) => {
                            if let Err(err) = show_in_folder(path) {
                                self.error = Some(format!("Could not open folder. {err}"));
                            }
                        }
                        DownloadAction::InstallExtension(path) => engine.install_extension(path),
                    }

                    ui.close();
                }
            });
    }
}

fn download_list<'a>(ui: &mut Ui, items: &'a [Download]) -> Option<DownloadAction<'a>> {
    let Some(newest) = items.last() else {
        ui.colored_label(palette(ui).muted, "No downloads to show.");
        return None;
    };

    let available = ui.ctx().content_rect().bottom() - ui.next_widget_position().y - 24.;
    let height = (available / ROW_HEIGHT).floor().clamp(1., 6.) * ROW_HEIGHT;
    let mut action = None;
    ScrollArea::vertical()
        .id_salt(newest.id)
        .min_scrolled_height(height)
        .max_height(height)
        .show_rows(ui, ROW_HEIGHT, items.len(), |ui, rows| {
            for index in rows {
                let item = &items[items.len() - 1 - index];
                if let Some(clicked) = ui.push_id(item.id, |ui| download_row(ui, item)).inner {
                    action = Some(clicked);
                }
            }
        });

    action
}

fn download_row<'a>(ui: &mut Ui, item: &'a Download) -> Option<DownloadAction<'a>> {
    let (row, hit) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let badge = Rect::from_center_size(row.left_center() + vec2(18., 0.), vec2(32., 38.));
    let folder = Rect::from_center_size(row.right_center() - vec2(16., 0.), vec2(30., 30.));
    let mut text = row
        .with_min_x(badge.right() + 12.)
        .with_max_x(folder.left() - 7.);

    let extension = item.path.extension().and_then(|s| s.to_str());
    let mut action = None;
    if matches!(item.status, DownloadStatus::Completed) {
        if extension.is_some_and(|ext| ext.eq_ignore_ascii_case("xpi"))
            && let Some(path) = item.path.to_str()
        {
            let rect = Align2::RIGHT_CENTER.align_size_within_rect(vec2(114., 28.), text);
            text.max.x = rect.left() - 8.;

            let label = RichText::new("Install extension").color(Color32::WHITE);
            let button = Button::new(label)
                .fill(Color32::from_rgb(28, 126, 70))
                .corner_radius(6.);
            if ui.place(rect, button).clicked() {
                action = Some(DownloadAction::InstallExtension(path));
            }
        }

        if icons::button(ui, folder, Icon::Folder, "Show in folder", true).clicked() {
            action = Some(DownloadAction::ShowInFolder(&item.path));
        }
    }

    let p = ui.painter();
    p.hline(row.x_range(), row.top(), (1., palette(ui).line));
    p.rect_filled(badge, 5., palette(ui).bar);
    p.rect_stroke(badge, 5., (1., palette(ui).line), StrokeKind::Inside);

    let total = item.total.filter(|&n| n > 0);
    if total.is_none() && matches!(item.status, DownloadStatus::InProgress) {
        Spinner::new()
            .color(palette(ui).blue)
            .paint_at(ui, Rect::from_center_size(badge.center(), vec2(20., 20.)));
    } else if let Some(ext) = extension
        && !ext.is_empty()
        && ext.len() <= 4
    {
        let size = if ext.len() == 4 { 9. } else { 11. };
        p.text(
            badge.center(),
            Align2::CENTER_CENTER,
            ext.to_ascii_uppercase(),
            FontId::proportional(size),
            palette(ui).blue,
        );
    } else {
        icons::draw(p, badge.center(), Icon::Downloads, palette(ui).blue, 0.9);
    }

    let name = item
        .path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Download");
    caption_at_size(
        ui,
        text.translate(vec2(0., -10.)),
        name,
        palette(ui).ink,
        14.,
    );
    hit.on_hover_ui(|ui| {
        ui.label(item.path.display().to_string());
        if let DownloadStatus::Failed(Some(reason)) = &item.status {
            ui.label(reason);
        }
    });

    let received = size(item.received);
    let mut color = palette(ui).muted;
    let status = match &item.status {
        DownloadStatus::InProgress if let Some(total) = total => {
            let fraction = (item.received as f64 / total as f64).min(1.) as f32;
            let track =
                Rect::from_min_size(text.left_bottom() - vec2(0., 9.), vec2(text.width(), 4.));
            p.rect_filled(track, 2., palette(ui).bar);
            p.rect_filled(
                track.with_max_x(track.left() + fraction * track.width()),
                2.,
                palette(ui).blue,
            );

            format!("{received} of {}  ·  {:.0}%", size(total), fraction * 100.)
        }
        DownloadStatus::InProgress => format!("Downloading  ·  {received}"),
        DownloadStatus::Paused => format!("Paused  ·  {received}"),
        DownloadStatus::Completed => format!("Completed  ·  {received}"),
        DownloadStatus::Canceled => "Canceled".into(),
        DownloadStatus::Failed(reason) => {
            color = ui.visuals().error_fg_color;
            match reason {
                Some(reason) => format!("Failed  ·  {reason}"),
                None => "Download failed".into(),
            }
        }
    };
    caption_at_size(ui, text.translate(vec2(0., 9.)), &status, color, 13.);

    action
}
