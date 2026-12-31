use eframe::egui::{Color32, Theme, Ui};

pub(super) const PRIMARY: Color32 = Color32::from_rgb(36, 93, 177);

pub(super) struct Palette {
    pub ink: Color32,
    pub muted: Color32,
    pub blue: Color32,
    pub line: Color32,
    pub bar: Color32,
    pub surface: Color32,
    pub page: Color32,
    pub sidebar: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub warning: Color32,
    pub error: Color32,
    pub error_fill: Color32,
}

const LIGHT: Palette = Palette {
    ink: Color32::from_rgb(35, 56, 85),
    muted: Color32::from_rgb(94, 113, 139),
    blue: Color32::from_rgb(36, 99, 182),
    line: Color32::from_rgb(206, 217, 231),
    bar: Color32::from_rgb(238, 243, 249),
    surface: Color32::WHITE,
    page: Color32::from_rgb(249, 250, 252),
    sidebar: Color32::from_rgb(239, 241, 245),
    hover: Color32::from_rgb(222, 231, 243),
    selected: Color32::from_rgb(218, 235, 255),
    warning: Color32::from_rgb(255, 241, 213),
    error: Color32::from_rgb(177, 46, 54),
    error_fill: Color32::from_rgb(255, 239, 240),
};

const DARK: Palette = Palette {
    ink: Color32::from_rgb(229, 235, 245),
    muted: Color32::from_rgb(166, 182, 203),
    blue: Color32::from_rgb(124, 184, 255),
    line: Color32::from_rgb(62, 78, 100),
    bar: Color32::from_rgb(34, 45, 61),
    surface: Color32::from_rgb(28, 37, 51),
    page: Color32::from_rgb(17, 24, 35),
    sidebar: Color32::from_rgb(23, 32, 45),
    hover: Color32::from_rgb(48, 64, 85),
    selected: Color32::from_rgb(36, 65, 101),
    warning: Color32::from_rgb(85, 61, 29),
    error: Color32::from_rgb(255, 141, 146),
    error_fill: Color32::from_rgb(79, 38, 45),
};

pub(super) fn palette(ui: &Ui) -> &'static Palette {
    for_theme(Theme::from_dark_mode(ui.visuals().dark_mode))
}

pub(super) fn for_theme(theme: Theme) -> &'static Palette {
    match theme {
        Theme::Light => &LIGHT,
        Theme::Dark => &DARK,
    }
}
