#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod bookmarks;
mod engine;
mod favicon;
mod history;
mod navigation;
mod passwords;
mod profile;
mod sync;
mod ui;

use std::{env, error::Error, fs, path};

use eframe::egui::{self, ColorImage, IconData, TextureOptions};

fn main() -> Result<(), Box<dyn Error>> {
    if engine::logins::is_host() {
        engine::logins::relay()?;

        return Ok(());
    }

    let mut args = env::args().skip(1);
    let (url, temporary) = match args.next() {
        Some(flag) if flag == "--private" => (args.next(), Some(tempfile::tempdir()?)),
        url => (url, None),
    };

    let private = temporary.is_some();
    let profile = match (&temporary, env::var_os("JANUA_PROFILE")) {
        (Some(dir), _) => dir.path().to_owned(),
        (None, Some(dir)) => path::absolute(dir)?,
        (None, None) => dirs::data_local_dir()
            .ok_or("No local data directory")?
            .join("Janua"),
    };

    fs::create_dir_all(&profile)?;

    let img = image::load_from_memory(include_bytes!("../resources/icon.png"))
        .expect("Invalid Janua icon")
        .thumbnail(128, 128)
        .into_rgba8();

    let icon = IconData {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    };

    let logo =
        ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(icon)
            .with_decorations(false)
            .with_inner_size([1210., 840.])
            .with_min_inner_size([480., 320.]),
        persistence_path: Some(profile.join("window.ron")),
        ..Default::default()
    };

    eframe::run_native(
        "Janua",
        options,
        Box::new(move |cc| {
            let ctx = &cc.egui_ctx;
            ctx.options_mut(|options| {
                options.zoom_with_keyboard = false;
                options.fallback_theme = egui::Theme::Light;
            });
            ctx.all_styles_mut(|style| {
                style.spacing.scroll = egui::style::ScrollStyle::solid();
                style.spacing.scroll.foreground_color = true;
            });
            let icon = ctx.load_texture("janua", logo, TextureOptions::LINEAR);
            let app = ui::Browser::new(ctx, profile, icon, url, private);

            Ok(Box::new(app))
        }),
    )?;

    Ok(())
}
