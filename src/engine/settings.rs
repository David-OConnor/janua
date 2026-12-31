use anyhow::{Result, ensure};
use eframe::egui::{Context, Rect, Theme, ThemePreference, pos2, vec2};
use serde::{Deserialize, Serialize};

use super::{
    Engine, Outgoing,
    messages::{client, server},
    wire::{self, CLIENT, Reader, SERVER, Wire, header},
};
use crate::profile::Preferences;

pub const CLEAR_DATA: &str = "about:settings#clearBrowsingData";

#[derive(Deserialize)]
pub(super) struct HubSettings {
    #[serde(flatten)]
    privacy: PrivacySettings,
    #[serde(rename = "configVariables")]
    config: Config,
}

#[derive(Deserialize)]
struct Config {
    #[serde(rename = "extensions.allow_unsigned")]
    allow_unsigned: bool,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacySettings {
    pub global_privacy_control: bool,
    pub background_networking: BackgroundNetworking,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
pub struct BackgroundNetworking {
    pub enabled: bool,
    pub features: Services,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Services {
    pub content_blocker_subscription_updates: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_checks: Option<bool>,
}

pub struct TimeRangeMenu {
    request: u64,
    pub view: u64,
    pub rect: Rect,
    pub options: Vec<(u32, String, bool)>,
}

impl TimeRangeMenu {
    pub(super) fn read(request: u64, view: u64, mut r: Reader<'_>) -> Result<Self> {
        let min = pos2(r.u32()? as i32 as f32, r.u32()? as i32 as f32);
        let size = vec2(r.u32()? as f32, r.u32()? as f32);
        r.take(4)?; // Font size

        let mut options = Vec::new();
        for _ in 0..r.u32()? {
            ensure!(r.u8()? == 0, "Expected a select option");
            let id = r.u32()?;
            let label = r.utf16()?;
            r.utf16()?; // Value
            let selected = r.u8()? != 0;
            ensure!(r.u8()? == 0, "Disabled time range");
            options.push((id, label, selected));
        }

        Ok(Self {
            request,
            view,
            rect: Rect::from_min_size(min, size),
            options,
        })
    }
}

impl Engine {
    fn update_settings(&mut self, changes: serde_json::Value) {
        self.settings_change += 1;
        let mut data = header(SERVER, server::UPDATE_SETTINGS, 0);
        data.put(self.settings_change);
        data.put(changes.to_string().as_str());
        self.send(data);
    }

    pub fn set_settings(&mut self, prefs: &Preferences) {
        self.website_theme = prefs.appearance.websites;
        self.update_settings(serde_json::json!({
            "appearance": {
                "interfaceTheme": prefs.appearance.interface.name(),
                "websiteColorScheme": self.website_theme.name(),
                "alwaysShowScrollbars": true,
            },
            "tabs": prefs.memory,
            "languages": prefs.browsing.languages,
            "browsingBehavior": { "enableAutoscroll": prefs.browsing.autoscroll },
        }));
        self.set_unloading(prefs.memory.discard_hidden_tabs_after_minutes != 0);
    }

    pub fn websites_dark(&self) -> bool {
        match self.website_theme {
            ThemePreference::System => self.system_dark,
            ThemePreference::Light => false,
            ThemePreference::Dark => true,
        }
    }

    pub fn update_theme(&mut self, ctx: &Context) {
        let interface_dark = ctx.theme() == Theme::Dark;
        if self.interface_dark != interface_dark {
            self.interface_dark = interface_dark;
            let mut data = header(SERVER, server::UI_INFO_CHANGED, 0);
            data.extend(wire::ui_info(interface_dark));
            self.send(data);
            for &view in self.surfaces.keys() {
                self.view(server::UPDATE_INTERFACE_COLOR_SCHEME, view, |_| {});
            }
        }

        let system_dark = ctx.system_theme() == Some(Theme::Dark);
        if self.system_dark == system_dark {
            return;
        }

        self.system_dark = system_dark;
        for &view in self.surfaces.keys() {
            let theme = wire::theme(system_dark);
            let mut data = header(SERVER, server::SET_SYSTEM_THEME, 0);
            data.put(view);
            data.put(true);
            data.put(theme.len() as u64);
            let _ = self.tx.send(Outgoing {
                data,
                theme: Some(theme),
            });
            self.view(
                server::SET_PAGE_BACKGROUND_COLOR_TO_SYSTEM_CANVAS,
                view,
                |b| b.put(system_dark),
            );
        }
    }

    // The Hub persists these settings and sends a snapshot even for an unchanged startup update.
    pub(super) fn settings_changed(&mut self, mut r: Reader<'_>) -> Result<()> {
        let len = r.u32()? as usize;
        let json = r.take(len)?;
        if r.u64()? == self.settings_change {
            self.settings = Some(serde_json::from_slice(json)?);
        }

        Ok(())
    }

    pub fn privacy(&self) -> Option<PrivacySettings> {
        self.settings.as_ref().map(|s| s.privacy)
    }

    pub fn set_privacy(&mut self, privacy: PrivacySettings) {
        self.update_settings(serde_json::json!(privacy));
        if let Some(settings) = &mut self.settings {
            settings.privacy = privacy;
        }
    }

    pub fn allow_unsigned_extensions(&self) -> Option<bool> {
        self.settings.as_ref().map(|s| s.config.allow_unsigned)
    }

    pub fn set_allow_unsigned_extensions(&mut self, allow: bool) {
        self.update_settings(serde_json::json!({
            "configVariables": { "extensions.allow_unsigned": allow }
        }));
        if let Some(settings) = &mut self.settings {
            settings.config.allow_unsigned = allow;
        }
    }

    pub fn open_data_dialog(&mut self, view: u64) {
        self.data_dialog = Some(view);
        self.load(view, CLEAR_DATA, None);
    }

    pub fn choose_time_range(&self, menu: &TimeRangeMenu, choice: Option<u32>) {
        let mut reply = header(CLIENT, client::REQUEST_SELECT_DROPDOWN + 1, menu.request);
        reply.put(choice.is_some());
        if let Some(id) = choice {
            reply.put(id);
        }
        self.send(reply);
    }
}
