use eframe::egui::{Button, Context, Id, Popup, PopupKind, Ui};

use super::{Browser, Page, SettingsText, heading, section, setting, switch};
use crate::{
    engine::{CLEAR_DATA, PrivacySettings},
    ui::menu::menu_style,
};

const CLEAR: &str = "Clear browsing data";
const GPC: &str = "Global Privacy Control";
const AUTOMATIC: &str = "Allow automatic service connections";
const FILTERS: &str = "Filter list updates";
const UPDATES: &str = "Ladybird update checks";

impl Browser {
    pub(in crate::ui) fn clear_data_settings(&mut self, ctx: &Context) {
        self.open_settings();
        self.settings.page = Page::Privacy;
        if self.tabs[self.active].is_local_settings() {
            self.open(ctx, self.active, CLEAR_DATA.into(), None);
        }
    }

    pub(in crate::ui) fn time_range_menu(&mut self, ui: &mut Ui) {
        let Some(menu) = &self.settings.time_range else {
            return;
        };

        let mut open = self.tabs[self.active].view == Some(menu.view);
        let mut selected = None;
        let anchor = (menu.rect / ui.ctx().pixels_per_point())
            .translate(ui.available_rect_before_wrap().min.to_vec2());
        Popup::new(
            Id::unique("time_range"),
            ui.ctx().clone(),
            anchor,
            ui.layer_id(),
        )
        .kind(PopupKind::Menu)
        .style(menu_style)
        .open_bool(&mut open)
        .show(|ui| {
            ui.set_width(anchor.width().max(110.));
            for (id, label, current) in &menu.options {
                if ui.selectable_label(*current, label).clicked() {
                    selected = Some(*id);
                    ui.close();
                }
            }
        });

        if !open {
            self.engine
                .as_ref()
                .unwrap()
                .choose_time_range(menu, selected);
            self.settings.time_range = None;
        }
    }

    pub(super) fn privacy_page(&mut self, ui: &mut Ui, query: &str) -> bool {
        let matches = |title: &str, keywords: &str| {
            title.to_lowercase().contains(query) || keywords.contains(query)
        };

        let clear = matches(
            CLEAR,
            "cookies site data cached files history downloads disk space",
        );
        let gpc = matches(GPC, "websites gpc sell share");
        let automatic = matches(
            AUTOMATIC,
            "automatic connections background networking services",
        );
        let filters = automatic || matches(FILTERS, "content blocking subscriptions");
        let updates = automatic || matches(UPDATES, "engine updates");
        if !clear && !gpc && !filters && !updates {
            return false;
        }

        heading(ui, Page::Privacy);
        if clear {
            section(ui, "Browsing data", |ui| {
                setting(
                    ui,
                    CLEAR,
                    "Clearing history also removes recently closed tabs for the selected period. Clearing cookies may sign you out.",
                    72.,
                    |ui| {
                        if ui
                            .add_sized([72., 28.], Button::new(ui.searchable_text("Clear…")))
                            .on_hover_text(command_key!("Shift+Delete"))
                            .clicked()
                        {
                            self.open(ui.ctx(), self.active, CLEAR_DATA.into(), None);
                        }
                    },
                );
            });
        }

        if !gpc && !filters && !updates {
            return true;
        }

        if self.engine.is_none() && self.error.is_some() {
            if !ui
                .searchable_button("Retry loading privacy settings")
                .clicked()
            {
                return true;
            }

            self.error = None;
        }

        let engine = self.engine(ui.ctx());
        let Some(mut privacy) = engine.privacy() else {
            ui.searchable_weak("Loading privacy settings…");

            return true;
        };

        if gpc {
            section(ui, "Websites", |ui| {
                switch(
                    ui,
                    GPC,
                    "Ask websites not to sell or share your data.",
                    &mut privacy.global_privacy_control,
                );
            });
        }

        if filters || updates {
            section(ui, "Automatic connections", |ui| {
                automatic_connections(ui, &mut privacy, filters, updates);
            });
        }

        if Some(privacy) != engine.privacy() {
            engine.set_privacy(privacy);
        }

        true
    }
}

fn automatic_connections(ui: &mut Ui, privacy: &mut PrivacySettings, filters: bool, updates: bool) {
    let network = &mut privacy.background_networking;
    switch(
        ui,
        AUTOMATIC,
        "Let enabled services connect in the background. This doesn’t affect normal browsing.",
        &mut network.enabled,
    );

    ui.add_enabled_ui(network.enabled, |ui| {
        if filters {
            ui.separator();
            switch(
                ui,
                FILTERS,
                "Keep subscribed content blocking lists up to date.",
                &mut network.features.content_blocker_subscription_updates,
            );
        }

        if updates {
            ui.separator();
            if let Some(checks) = &mut network.features.update_checks {
                switch(
                    ui,
                    UPDATES,
                    "Check for new Ladybird releases. This sends your engine version and system information.",
                    checks,
                );
            } else {
                ui.searchable_weak("Updates for this build of Ladybird are managed externally.");
            }
        }
    });
}
