pub mod developer;
pub mod menus;

use anyhow::{Result, ensure};
use eframe::egui::{Color32, Context, TextureHandle, TextureOptions, Vec2, vec2};
use url::Url;

use super::{
    Engine, MAIN_WINDOW,
    messages::{client, server},
    platform::Attachment,
    surface,
    wire::{CLIENT, Reader, SERVER, Wire, header},
};

pub enum Event {
    ChooseFile,
    Prompt(Prompt),
    Actions(Vec<Action>),
    Shortcuts(Vec<String>),
    OpenPopup {
        view: u64,
        owner: u64,
        id: String,
        size: Vec2,
    },
    ResizePopup(u64, Vec2),
    ShowPopup(u64),
    ClosePopup(u64),
    OpenSidebar(u64, String),
    ShowSidebar(u64, bool),
    CloseSidebar(u64),
    OpenWindow {
        key: u64,
        view: u64,
        name: String,
        origin: String,
        size: [u32; 2],
        focused: bool,
    },
    Window(u64, WindowRequest),
    ContextMenu(menus::ContextMenu),
    MenuWord(u64, u64, String),
    MenuItems(u64, Vec<menus::Menu>),
    RefreshMenu(u64, u64, menus::Menu),
}

pub enum WindowRequest {
    Move(Vec<(u64, usize)>),
    Activate(u64),
    Pin(u64, bool),
    Close(u64),
    RemoveWindow(u64),
}

pub(super) struct PopupRequest {
    request: Option<u64>,
    url: Url,
    navigation: Option<String>,
    scripts_can_close: bool,
    name: String,
    focused: bool,
    size: [u32; 2],
}

impl PopupRequest {
    fn read(request: u64, mut r: Reader) -> Result<Self> {
        fn optional_i32(r: &mut Reader) -> Result<Option<i32>> {
            if r.u8()? == 0 {
                return Ok(None);
            }

            Ok(Some(r.u32()? as i32))
        }

        ensure!(r.u32()? == 1, "Expected one URL");
        let url = Url::parse(&r.text()?)?;
        ensure!(
            matches!(url.scheme(), "https" | "http")
                && url.username().is_empty()
                && url.password().is_none()
                && r.u8()? == 0,
            "Expected a web URL without a blob entry"
        );

        let scripts_can_close = r.u8()? != 0;
        let name = r.text()?;
        let focused = if r.u8()? != 0 { r.u8()? != 0 } else { true };
        if r.u8()? != 0 {
            r.u8()?; // Window state
        }
        ensure!(r.u8()? != 0, "Expected a popup");

        optional_i32(&mut r)?; // Left
        optional_i32(&mut r)?; // Top
        let width = optional_i32(&mut r)?.unwrap_or(800).clamp(320, 1920) as u32;
        let height = optional_i32(&mut r)?.unwrap_or(600).clamp(240, 1080) as u32;
        r.u8()?; // Draw attention
        if r.u8()? != 0 {
            r.skip_text()?; // Title prefix
        }
        ensure!(
            r.u8()? == 0 && r.0.is_empty(),
            "Expected a non-private window"
        );

        Ok(Self {
            request: Some(request),
            url,
            navigation: None,
            scripts_can_close,
            name,
            focused,
            size: [width, height],
        })
    }
}

pub struct Action {
    pub id: String,
    pub name: String,
    pub pinned: bool,
    pub page_action: bool,
    pub options: bool,
    pub sidebar: bool,
    default: ActionState,
    tabs: Vec<(u64, ActionState)>,
}

impl Action {
    pub fn state(&self, view: Option<u64>) -> &ActionState {
        self.tabs
            .iter()
            .find(|(id, _)| Some(*id) == view)
            .map_or(&self.default, |(_, state)| state)
    }
}

pub struct ActionState {
    pub title: String,
    pub icon: Option<TextureHandle>,
    pub badge: String,
    pub background: Option<Color32>,
    pub foreground: Option<Color32>,
    pub enabled: bool,
}

pub struct Group {
    pub heading: String,
    pub lines: Vec<String>,
}

#[derive(Default)]
pub struct Prompt {
    pub request: u64,
    reply: u32,
    pub title: String,
    pub version: String,
    pub intro: String,
    pub groups: Vec<Group>,
    pub kept_intro: Option<String>,
    pub kept: Vec<Group>,
    pub notice: String,
    pub unsigned: bool,
    pub accept: &'static str,
    pub deny: &'static str,
    pub confirm_view: Option<u64>,
}

impl Prompt {
    fn install(request: u64, r: &mut Reader) -> Result<Self> {
        let update = r.u8()? != 0;
        let title = r.text()?;
        let version = r.text()?;
        let intro = r.text()?;
        let groups = groups_from_wire(r)?;
        let kept_intro = if r.u8()? != 0 { Some(r.text()?) } else { None };
        let kept = groups_from_wire(r)?;
        let notice = r.text()?;
        let unsigned = r.u8()? == 0;
        let review = r.u8()? != 0;
        // Janua Passwords is loaded from a folder and owns a native messaging host.
        ensure!(
            r.u8()? == 0,
            "This extension would replace a bundled extension."
        );

        Ok(Self {
            request,
            reply: client::EXTENSION_INSTALL_PROMPT + 1,
            title,
            version,
            intro,
            groups,
            kept_intro,
            kept,
            notice,
            unsigned,
            accept: if review {
                "Allow"
            } else if update {
                "Update"
            } else {
                "Add"
            },
            deny: "Cancel",
            confirm_view: None,
        })
    }

    pub(super) fn removal(request: u64, mut r: Reader) -> Result<Self> {
        let view = r.u64()?;
        // Internal pages have an opaque origin.
        ensure!(r.u8()? == 1 && r.u32()? == 16, "Expected opaque origin");
        r.take(16)?;
        ensure!(r.take(2)? == [0, 0], "Unexpected origin");
        let title = r.utf16()?;
        ensure!(r.0.is_empty(), "Unexpected confirmation");

        Ok(Self {
            request,
            reply: client::REQUEST_CONFIRM + 1,
            title,
            confirm_view: Some(view),
            accept: "Remove",
            deny: "Cancel",
            ..Self::default()
        })
    }
}

fn strings(r: &mut Reader) -> Result<Vec<String>> {
    (0..r.u32()?).map(|_| r.text()).collect()
}

fn groups_from_wire(r: &mut Reader) -> Result<Vec<Group>> {
    (0..r.u32()?)
        .map(|_| {
            Ok(Group {
                heading: r.text()?,
                lines: strings(r)?,
            })
        })
        .collect()
}

fn color(r: &mut Reader) -> Result<Option<Color32>> {
    if r.u8()? == 0 {
        return Ok(None);
    }

    let [b, g, r, a] = r.u32()?.to_le_bytes();

    Ok(Some(Color32::from_rgba_unmultiplied(r, g, b, a)))
}

fn actions(r: &mut Reader, mut handles: &[Attachment], ctx: &Context) -> Result<Vec<Action>> {
    let mut state = |r: &mut Reader| -> Result<ActionState> {
        let title = r.text()?;
        let icon = if let Some(image) = surface::favicon(r, handles)? {
            handles = &handles[1..];
            Some(ctx.load_texture("extension", image, TextureOptions::LINEAR))
        } else {
            None
        };

        Ok(ActionState {
            title,
            icon,
            badge: r.text()?,
            background: color(r)?,
            foreground: color(r)?,
            enabled: r.u8()? != 0,
        })
    };

    let mut actions = Vec::new();
    for _ in 0..r.u32()? {
        let id = r.text()?;
        let name = r.text()?;
        let default = state(r)?;
        let mut tabs = Vec::new();
        for _ in 0..r.u32()? {
            tabs.push((r.u64()?, state(r)?));
        }

        actions.push(Action {
            id,
            name,
            default,
            tabs,
            pinned: r.u8()? != 0,
            page_action: r.u8()? != 0,
            options: r.u8()? != 0,
            sidebar: r.u8()? != 0,
        });
        r.u8()?; // Private windows
    }
    r.u8()?; // Has loaded extensions

    Ok(actions)
}

fn size(r: &mut Reader) -> Result<Vec2> {
    Ok(vec2(r.u32()? as f32, r.u32()? as f32))
}

impl Engine {
    pub fn open_window(&mut self, url: Url, navigation: Option<String>, scale: f32) {
        let key = self.request_id();
        let popup = PopupRequest {
            request: None,
            name: url.host_str().unwrap_or(url.as_str()).to_owned(),
            url,
            navigation,
            scripts_can_close: false,
            focused: true,
            size: [1100, 760],
        };
        self.pending_popups.insert(key, popup);
        self.create(key, scale);
    }

    pub fn cancel_window_request(&mut self, request: u64) {
        self.extension_closes
            .retain(|_, (original, _)| *original != request);
        self.pending_popups
            .retain(|_, popup| popup.request != Some(request));
    }

    pub(super) fn window_request(
        &mut self,
        request: u64,
        mut r: Reader,
        scale: f32,
    ) -> Result<Option<super::Event>> {
        let kind = r.u8()?;
        let mut moves = Vec::new();
        for _ in 0..r.u32()? {
            let view = r.u64()?;
            if r.u64()? != MAIN_WINDOW {
                self.answer_window(request, Err("Tabs cannot move into a popup"));
                return Ok(None);
            }
            moves.push((view, r.u32()? as usize));
        }
        let view = if r.u8()? != 0 { Some(r.u64()?) } else { None };
        let key = r.u64()?;
        let pinned = r.u8()? != 0;
        let action = match (kind, view) {
            (0, _) => WindowRequest::Move(moves),
            (1, Some(id)) => WindowRequest::Activate(id),
            (2, Some(id)) => WindowRequest::Pin(id, pinned),
            (3, None) => {
                let Ok(popup) = PopupRequest::read(request, r) else {
                    self.answer_window(
                        request,
                        Err("Expected a non-private popup with one web URL"),
                    );
                    return Ok(None);
                };

                let key = self.request_id();
                self.pending_popups.insert(key, popup);
                self.create(key, scale);

                return Ok(None);
            }
            (5, _) => WindowRequest::RemoveWindow(key),
            (6, Some(id)) => {
                // Have the Hub recheck beforeunload for the same document.
                let check = self.request_id();
                self.extension_closes.insert(check, (request, id));
                let mut data = header(SERVER, server::CONFIRM_EXTENSION_CLOSE, check);
                data.put(id);
                self.send(data);

                return Ok(None);
            }
            _ => {
                self.answer_window(request, Err("Unsupported window operation"));
                return Ok(None);
            }
        };

        Ok(Some(super::Event::Extension(Event::Window(
            request, action,
        ))))
    }

    pub(super) fn popup_created(
        &mut self,
        key: u64,
        view: u64,
        popup: PopupRequest,
    ) -> Option<super::Event> {
        if view == 0 {
            if let Some(id) = popup.navigation {
                self.release_navigation(&id);
            }

            if let Some(request) = popup.request {
                self.answer_window(request, Err("Could not open popup"));
                return None;
            }

            return Some(super::Event::Notice("Could not open window.".into()));
        }

        self.attach(view);
        self.show(view, true);
        if popup.scripts_can_close {
            self.view(server::ALLOW_SCRIPTS_TO_CLOSE, view, |_| {});
        }

        // windows.create resolves with the window and tab from this report.
        self.report_popup(key, view, popup.size, popup.focused, false);
        self.load(view, popup.url.as_str(), popup.navigation.as_deref());
        if let Some(request) = popup.request {
            self.answer_window(request, Ok(Some(key)));
        }

        Some(super::Event::Extension(Event::OpenWindow {
            key,
            view,
            name: popup.name,
            origin: popup.url.origin().ascii_serialization(),
            size: popup.size,
            focused: popup.focused,
        }))
    }

    pub fn answer_window(&self, request: u64, result: Result<Option<u64>, &str>) {
        let mut reply = header(CLIENT, client::WINDOW_REQUEST + 1, request);
        reply.put(result.is_err());
        if let Err(error) = result {
            reply.put(error);
        }
        let key = result.ok().flatten();
        reply.put(key.is_some());
        if let Some(key) = key {
            reply.put(key);
        }

        self.send(reply);
    }

    pub(super) fn extension_event(
        &mut self,
        id: u32,
        request: u64,
        mut r: Reader,
        handles: &[Attachment],
        ctx: &Context,
    ) -> Result<Event> {
        // The Hub reads the package before asking for approval or reporting an error.
        if matches!(
            id,
            client::EXTENSION_INSTALL_PROMPT | client::EXTENSION_NOTICE
        ) {
            self.pending_xpi = None;
        }

        let event = match id {
            client::EXTENSION_SHORTCUTS_CHANGED => Event::Shortcuts(strings(&mut r)?),
            client::EXTENSION_ACTIONS_CHANGED => Event::Actions(actions(&mut r, handles, ctx)?),
            client::EXTENSION_SIDEBAR_OPEN => {
                let view = r.u64()?;
                r.u64()?; // Window key

                Event::OpenSidebar(view, r.text()?)
            }
            client::EXTENSION_SIDEBAR_VISIBILITY => Event::ShowSidebar(r.u64()?, r.u8()? != 0),
            client::EXTENSION_SIDEBAR_CLOSE => Event::CloseSidebar(r.u64()?),
            client::EXTENSION_POPUP_OPEN => Event::OpenPopup {
                view: r.u64()?,
                owner: r.u64()?,
                id: r.text()?,
                size: size(&mut r)?,
            },
            client::EXTENSION_POPUP_RESIZE => Event::ResizePopup(r.u64()?, size(&mut r)?),
            client::EXTENSION_POPUP_SHOW => Event::ShowPopup(r.u64()?),
            client::EXTENSION_POPUP_CLOSE => Event::ClosePopup(r.u64()?),
            client::EXTENSION_INSTALL_PROMPT => Event::Prompt(Prompt::install(request, &mut r)?),
            client::EXTENSION_PERMISSION_PROMPT => Event::Prompt(Prompt {
                request,
                reply: id + 1,
                title: r.text()?,
                intro: r.text()?,
                groups: groups_from_wire(&mut r)?,
                deny: "Deny",
                accept: "Allow",
                ..Prompt::default()
            }),
            client::EXTENSION_NOTICE => Event::Prompt(Prompt {
                title: r.text()?,
                notice: r.text()?,
                deny: "OK",
                ..Prompt::default()
            }),
            client::CHOOSE_EXTENSION_TO_INSTALL => Event::ChooseFile,
            _ => anyhow::bail!("Unknown extension message"),
        };

        Ok(event)
    }

    pub fn install_extension(&self, path: &str) {
        let mut data = header(SERVER, server::INSTALL_EXTENSION_FROM_FILE, 0);
        data.put(path);
        self.send(data);
    }

    pub fn install_downloaded_extension(&mut self, file: tempfile::TempPath) -> Result<()> {
        ensure!(
            self.pending_xpi.is_none(),
            "Another extension is being checked."
        );

        let Some(path) = file.to_str() else {
            anyhow::bail!("The extension path must be valid UTF-8.");
        };

        self.install_extension(path);
        self.pending_xpi = Some(file);

        Ok(())
    }

    pub fn answer_extension(&self, prompt: &Prompt, accepted: bool) {
        if prompt.request == 0 {
            return;
        }

        let mut reply = header(CLIENT, prompt.reply, prompt.request);
        reply.put(accepted);
        self.send(reply);
    }

    pub fn extension_action(&self, view: u64, action: &Action) {
        self.view(server::EXTENSION_ACTION_CLICKED, view, |b| {
            b.put(action.id.as_str());
            b.put(action.sidebar);
        });
    }

    pub fn extension_options(&self, view: u64, id: &str) {
        self.view(server::OPEN_EXTENSION_OPTIONS_PAGE, view, |b| b.put(id));
    }

    pub fn pin_extension(&self, id: &str, pinned: bool) {
        let mut data = header(SERVER, server::SET_EXTENSION_PINNED, 0);
        data.put(id);
        data.put(pinned);
        self.send(data);
    }

    pub fn extension_command(&self, view: u64, key: &str) {
        self.view(server::EXTENSION_COMMAND_ACTIVATED, view, |b| b.put(key));
    }

    pub fn sidebar_opened(&self, view: u64) {
        self.view(server::EXTENSION_SIDEBAR_OPENED, view, |_| {});
    }

    pub fn popup_shown(&self, view: u64) {
        self.view(server::EXTENSION_POPUP_DID_SHOW, view, |_| {});
    }

    pub fn dismiss_popup(&mut self, view: u64) {
        self.view(server::EXTENSION_POPUP_DISMISSED, view, |_| {});
        if self.surfaces.remove(&view).is_some() {
            self.view(server::DESTROY_VIEW, view, |_| {});
        }
    }
}
