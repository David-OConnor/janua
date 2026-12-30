//! Ladybird 2026.53.0 UI endpoint.
mod input;
mod memory;
mod messages;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
mod settings;
mod surface;
mod wire;

use std::{
    collections::HashMap,
    env,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread,
};

use anyhow::{Context, Result, bail, ensure};
use eframe::egui::{self, CursorIcon};
use messages::{client, server};
use surface::Surface;
use wire::{CLIENT, Packet, Reader, SERVER, Wire, header};

pub use input::Input;
pub use memory::Discarded;
pub use settings::{CLEAR_DATA, PrivacySettings, TimeRangeMenu};

const VERSION: &str = "2026.53.0";

pub enum Event {
    Created {
        request: u64,
        view: u64,
    },
    Open {
        url: String,
        activate: bool,
        navigation: Option<String>,
    },
    Adopt(u64),
    Activate(u64),
    Close(u64),
    Discard(u64, u64),
    Discarded(u64, Discarded),
    RestoreFailed(u64),
    Title(u64, String),
    Url(u64, String),
    Loading(u64, bool),
    History(u64, bool, bool),
    HistoryCleared(i64),
    TimeRange(TimeRangeMenu),
    Hover(u64, String),
    Favicon(u64, Option<egui::ColorImage>),
    Cursor(u64, CursorIcon),
    Crash(u64, bool),
    Notice(String),
}

#[derive(Clone, Copy)]
pub enum Action {
    Back,
    Forward,
    Reload,
    Stop,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    Copy,
    Cut,
    SelectAll,
}

fn executable() -> PathBuf {
    if let Some(path) = env::var_os("JANUA_HUB") {
        return path.into();
    }

    #[cfg(windows)]
    for base in ["ProgramFiles", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(env::var_os)
    {
        for dir in ["Ladybird", "Programs/Ladybird"] {
            let exe = PathBuf::from(&base).join(dir).join("bin/ladybird-hub.exe");
            if exe.is_file() {
                return exe;
            }
        }
    }

    #[cfg(target_os = "linux")]
    for file in [
        "/opt/ladybird/libexec/ladybird-hub",
        "/opt/ladybird/bin/ladybird-hub",
        "/usr/libexec/ladybird-hub",
    ] {
        if Path::new(file).is_file() {
            return file.into();
        }
    }

    "ladybird-hub".into()
}

struct Outgoing {
    data: Vec<u8>,
    theme: Option<Vec<u8>>,
}

pub struct Engine {
    tx: Sender<Outgoing>,
    rx: Receiver<Result<Packet>>,
    surfaces: HashMap<u64, Surface>,
    memory: memory::Memory,
    settings_change: u64,
    privacy: Option<PrivacySettings>,
    data_dialog: Option<u64>,
}

fn connect(
    profile: &Path,
    commands: Receiver<Outgoing>,
    deliver: impl Fn(Result<Packet>) -> bool,
) -> Result<()> {
    let path = executable();
    let mut check = Command::new(&path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        check.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }

    let version = check.arg("--version").output().with_context(|| {
        format!(
            "Can't start {}. Install Ladybird {VERSION} or set JANUA_HUB.",
            path.display()
        )
    })?;
    let reported = String::from_utf8_lossy(&version.stdout);
    ensure!(
        version.status.success() && reported.split_whitespace().last() == Some(VERSION),
        "Janua requires Ladybird {VERSION}. Found {}. Set JANUA_HUB to a matching Hub.",
        reported.trim()
    );

    let mut cmd = Command::new(path);
    cmd.arg(format!("--ui-pid={}", std::process::id()))
        .arg(format!("--ui-info={}", wire::ui_info()))
        .arg("--profile-path")
        .arg(profile);

    let (mut child, mut reader, mut writer) = platform::spawn(&mut cmd)?;
    writer.send(&header(SERVER, server::INITIALIZE, 1), None)?;

    drop(cmd);
    loop {
        let packet = reader.recv().context(
            "Ladybird did not initialize. Check the profile path and close any other Janua window.",
        )?;
        let mut r = Reader(&packet.bytes);
        if r.u32()? == SERVER && r.u32()? == server::INITIALIZE_REPLY {
            break;
        }
        if !deliver(Ok(packet)) {
            return Ok(());
        }
    }

    writer.send(&header(SERVER, server::UI_DID_START, 0), None)?;

    thread::spawn(move || {
        for command in commands {
            if writer
                .send(&command.data, command.theme.as_deref())
                .is_err()
            {
                break;
            }
        }
        writer.disconnect();
    });

    loop {
        let packet = reader.recv().context("Ladybird disconnected");
        if let Ok(packet) = &packet {
            // Input acknowledgements carry no state for Janua. Don't wake the UI for them.
            let mut r = Reader(&packet.bytes);
            if r.u32()? == CLIENT
                && (client::FINISH_HANDLING_KEY_EVENT..=client::RELEASE_INPUT).contains(&r.u32()?)
            {
                continue;
            }
        }

        let closed = packet.is_err();
        if !deliver(packet) || closed {
            break;
        }
    }
    drop(reader);
    let _ = child.wait();

    Ok(())
}

impl Engine {
    pub fn start(ctx: egui::Context, profile: PathBuf) -> Self {
        let (tx, commands) = mpsc::channel();
        let (events, rx) = mpsc::sync_channel(256);

        thread::spawn(move || {
            let deliver = |event| {
                let open = events.send(event).is_ok();
                ctx.request_repaint();

                open
            };

            if let Err(err) = connect(&profile, commands, deliver) {
                deliver(Err(err));
            }
        });

        Self {
            tx,
            rx,
            surfaces: HashMap::new(),
            memory: memory::Memory::default(),
            settings_change: 0,
            privacy: None,
            data_dialog: None,
        }
    }

    fn send(&self, data: Vec<u8>) {
        // A disconnected sender is reported through the receive side.
        let _ = self.tx.send(Outgoing { data, theme: None });
    }

    fn view(&self, id: u32, view: u64, args: impl FnOnce(&mut Vec<u8>)) {
        let mut bytes = header(SERVER, id, 0);
        bytes.put(view);
        args(&mut bytes);
        self.send(bytes);
    }

    pub fn create(&self, request: u64, scale: f32) {
        let theme = wire::theme();
        let data = wire::create(request, scale.into(), theme.len());

        let _ = self.tx.send(Outgoing {
            data,
            theme: Some(theme),
        });
    }

    pub fn attach(&mut self, view: u64) {
        self.surfaces.entry(view).or_default();
        self.view(server::SET_PRESENTS_FROM_CPU_MEMORY, view, |b| b.put(true)); // CPU-accessible backing stores
        self.report_history(view);
    }

    pub fn close(&mut self, view: u64) {
        if self.data_dialog == Some(view) {
            self.data_dialog = None;
        }

        self.surfaces.remove(&view);
        self.view(server::PREPARE_FOR_IMMEDIATE_CLOSE, view, |_| {});
        self.view(server::DESTROY_VIEW, view, |_| {});
    }

    pub fn show(&mut self, view: u64, visible: bool) {
        if !visible && let Some(surface) = self.surfaces.get_mut(&view) {
            surface.hide();
        }

        self.view(server::SET_CURRENT_TAB_OF_WINDOW, view, |b| b.put(visible));
        self.view(server::SET_SYSTEM_VISIBILITY_STATE, view, |b| {
            b.put(!visible)
        }); // VisibilityState::Visible = 0
    }

    pub fn focus(&self, view: u64, focused: bool) {
        self.view(server::SET_HAS_SYSTEM_FOCUS, view, |b| b.put(focused));
    }

    pub fn resize(&self, view: u64, [w, h]: [u32; 2], scale: f32) {
        self.view(server::SET_VIEWPORT, view, |b| {
            b.put(w);
            b.put(h);
            b.put(f64::from(scale));
        });
    }

    pub fn load(&self, view: u64, url: &str, navigation: Option<&str>) {
        if let Some(id) = navigation {
            self.view(server::LOAD_HELD_NAVIGATION, view, |b| {
                wire::put_utf16(b, id)
            });
            return;
        }

        self.view(server::LOAD, view, |b| {
            b.put(url);
            b.put(false); // No blob entry
            b.put(0u8); // Automatic history behavior
        });
    }

    pub fn act(&self, view: u64, action: Action) {
        let id = match action {
            Action::Back | Action::Forward => server::TRAVERSE_THE_HISTORY_BY_DELTA,
            Action::Reload => server::RELOAD,
            Action::Stop => server::STOP_LOADING,
            Action::Cut => server::CUT_SELECTION,
            Action::Copy => server::COPY_SELECTION,
            Action::SelectAll => server::SELECT_ALL,
            Action::ZoomIn => server::ZOOM_IN,
            Action::ZoomOut => server::ZOOM_OUT,
            Action::ResetZoom => server::RESET_ZOOM,
        };
        self.view(id, view, |b| match action {
            Action::Back => b.put(-1),
            Action::Forward => b.put(1),
            Action::Reload => b.put(false),
            _ => {}
        });
    }

    pub fn texture(&mut self, view: u64, ctx: &egui::Context) -> Option<&egui::TextureHandle> {
        self.surfaces.get_mut(&view)?.texture(ctx)
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> Result<Option<Event>> {
        for _ in 0..256 {
            let packet = match self.rx.try_recv() {
                Ok(packet) => packet?,
                Err(TryRecvError::Empty) => return Ok(None),
                Err(TryRecvError::Disconnected) => bail!("Ladybird shut down"),
            };
            if let Some(event) = self.handle(packet, ctx)? {
                return Ok(Some(event));
            }
        }
        ctx.request_repaint();

        Ok(None)
    }

    fn handle(&mut self, packet: Packet, ctx: &egui::Context) -> Result<Option<Event>> {
        let mut r = Reader(&packet.bytes);
        let endpoint = r.u32()?;
        let id = r.u32()?;
        let request = r.u64()?;

        if endpoint == SERVER && id == server::CREATE_VIEW_REPLY {
            let view = r.u64()?;
            ensure!(view != 0, "Ladybird could not create the tab");

            return Ok(Some(Event::Created { request, view }));
        }
        if endpoint == SERVER {
            return self.memory_reply(id, request, r, !packet.handles.is_empty());
        }
        if endpoint != CLIENT {
            return Ok(None);
        }
        if request != 0 && id != u32::MAX {
            if id == client::REQUEST_SELECT_DROPDOWN
                && let Some(view) = self.data_dialog
                && r.u64()? == view
                && let Ok(menu) = TimeRangeMenu::read(request, view, r)
            {
                return Ok(Some(Event::TimeRange(menu)));
            }

            // Deny unsupported prompts. Abandon any other request per LibIPC.
            let answer: Option<&[u8]> = match id {
                client::REQUEST_BEFORE_UNLOAD => Some(&[1]), // beforeunload
                client::REQUEST_EXTERNAL_URL_CONFIRMATION
                | client::REQUEST_PASSKEY_CHOICE
                | client::REQUEST_PIN
                | client::REQUEST_DATE_PICKER
                | client::REQUEST_CONFIRM
                | client::REQUEST_PROMPT
                | client::REQUEST_DISPLAY_CAPTURE_CHOICE
                | client::REQUEST_PASTE_CONFIRMATION
                | client::REQUEST_SELECT_DROPDOWN => Some(&[0]),
                client::REQUEST_PERMISSION => Some(&[3]), // Permission dismissed
                client::REQUEST_ALERT => Some(&[]),
                client::APP_READ_CLIPBOARD_TEXT => Some(&[1, 0, 0, 0, 0]), // No ambient clipboard reads
                client::APP_READ_CLIPBOARD_ITEM => Some(&[0; 4]),
                client::REQUEST_AUTHENTICATION => Some(&[0, 1, 0, 0, 0, 0]),
                _ => None,
            };
            let mut reply = header(CLIENT, if answer.is_some() { id + 1 } else { 0 }, request);
            reply.extend_from_slice(answer.unwrap_or_default());
            self.send(reply);

            return Ok(None);
        }

        match id {
            client::APP_OPEN_URL_IN_NEW_TAB
            | client::APP_OPEN_URL_IN_NEW_WINDOW
            | client::APP_OPEN_NAVIGATION_IN_NEW_TAB
            | client::APP_OPEN_NAVIGATION_IN_NEW_WINDOW => {
                let url = r.text()?;
                let mut activate = true;
                let mut navigation = None;
                if r.u8()? == 0 {
                    if id == client::APP_OPEN_URL_IN_NEW_TAB {
                        activate = r.u32()? == 0;
                    } else if id >= client::APP_OPEN_NAVIGATION_IN_NEW_TAB && r.u8()? == 0 {
                        r.take(1)?; // History handling
                        if r.u8()? == 0 {
                            r.take(8)?; // Referrer policy and user involvement
                            navigation = Some(r.utf16()?);
                        }
                    }
                }

                return Ok(Some(Event::Open {
                    url,
                    activate,
                    navigation,
                }));
            }
            client::APP_SET_CLIPBOARD_TEXT => {
                ctx.copy_text(r.text()?);

                return Ok(None);
            }
            client::APP_INSERT_CLIPBOARD_ITEM
                if r.u32()? > 0 && r.text()? == "text/plain" && r.u8()? == 0 =>
            {
                ctx.copy_text(r.text()?);

                return Ok(None);
            }
            client::APP_DID_CLEAR_HISTORY_SINCE => {
                return Ok(Some(Event::HistoryCleared(r.u64()? as i64)));
            }
            client::APP_OPEN_VIEW_IN_NEW_TAB => return Ok(Some(Event::Adopt(r.u64()?))),
            client::APP_DISPLAY_ERROR_DIALOG => return Ok(Some(Event::Notice(r.text()?))),
            client::SETTINGS_CHANGED => {
                self.settings_changed(r)?;

                return Ok(None);
            }
            client::REFRESH_EXTENSION_MENU..=client::COMPOSITOR_LAYERS_CHANGE => {}
            _ => return Ok(None),
        }

        let view = r.u64()?;
        let event = match id {
            client::FAVICON_CHANGE => {
                // Keep the current icon if a replacement fails to decode.
                let Ok(image) = surface::favicon(&mut r, &packet.handles) else {
                    return Ok(None);
                };

                Event::Favicon(view, image)
            }
            client::OPEN_NEW_VIEW => Event::Adopt(r.u64()?),
            client::INSTALL_BACKING_STORES | client::ADD_BACKING_STORES => {
                if id == client::INSTALL_BACKING_STORES {
                    r.u64()?; // Page id
                }
                if let Some(surface) = self.surfaces.get_mut(&view) {
                    surface.install(
                        &mut r,
                        &packet.handles,
                        id == client::INSTALL_BACKING_STORES,
                    )?;
                }

                return Ok(None);
            }
            client::RETIRE_BACKING_STORES => {
                if let Some(s) = self.surfaces.get_mut(&view) {
                    s.retire(&mut r)?;
                }

                return Ok(None);
            }
            client::PRESENT_BACKING_STORE => {
                let page = r.u64()?;
                let bitmap = r.u32()?;
                let size = [r.u32()? as usize, r.u32()? as usize];
                let release = self
                    .surfaces
                    .get_mut(&view)
                    .map_or(bitmap, |s| s.present(bitmap, size));
                self.view(server::RELEASE_BACKING_STORE, page, |b| b.put(release));

                return Ok(None);
            }
            client::ACCEPT_PRESENTED_BACKING_STORE => {
                if let Some(s) = self.surfaces.get_mut(&view) {
                    s.accept(
                        r.u32()?,
                        [
                            r.u32()? as usize,
                            r.u32()? as usize,
                            r.u32()? as usize,
                            r.u32()? as usize,
                        ],
                    );
                }

                return Ok(None);
            }
            client::CLEAR_BACKING_STORES => {
                if let Some(s) = self.surfaces.get_mut(&view) {
                    s.clear();
                }

                return Ok(None);
            }
            client::STATE_CHANGED => {
                let Some((back, forward)) = history(&mut r)? else {
                    return Ok(None);
                };

                Event::History(view, back, forward)
            }
            client::ACTIVATE_TAB | client::ACTIVATE_TAB_AND_WINDOW => Event::Activate(view),
            client::CLOSE => Event::Close(view),
            client::DISCARD => Event::Discard(view, r.u64()?),
            client::LINK_HOVER => Event::Hover(view, r.text()?),
            client::LINK_UNHOVER => Event::Hover(view, String::new()),
            client::TITLE_CHANGE => Event::Title(view, r.utf16()?),
            client::URL_CHANGE => Event::Url(view, r.text()?),
            client::LOADING_STATE_CHANGE => Event::Loading(view, r.u8()? != 0),
            client::CURSOR_CHANGE if r.u8()? == 0 => Event::Cursor(
                view,
                match r.u32()? {
                    3 => CursorIcon::Crosshair,
                    4 | 24 => CursorIcon::Text,
                    11 => CursorIcon::PointingHand,
                    13 => CursorIcon::Grab,
                    14 => CursorIcon::Grabbing,
                    17 => CursorIcon::Move,
                    18 => CursorIcon::Wait,
                    20 => CursorIcon::NotAllowed,
                    _ => CursorIcon::Default,
                },
            ),
            client::FULLSCREEN_WINDOW => {
                self.view(server::DENY_FULLSCREEN_WINDOW, view, |_| {});

                return Ok(None);
            }
            client::CRASH_OVERLAY_STATE_CHANGE => Event::Crash(view, r.u8()? != 0),
            _ => return Ok(None),
        };

        Ok(Some(event))
    }
}

// Read the prefix of Hub::ViewState through the two history flags.
fn history(r: &mut Reader) -> Result<Option<(bool, bool)>> {
    for index in 0..4 {
        if index >= 2 && r.u8()? == 0 {
            continue;
        }

        r.skip_text()?;
        if r.u8()? != 0 {
            return Ok(None); // Blob URL with an origin descriptor
        }
    }
    let latin = r.u8()? != 0;
    let units = r.u32()? as usize;
    r.take(units * if latin { 1 } else { 2 })?;
    r.skip_text()?; // Handle
    r.take(2)?;
    r.skip_text()?; // Failed URL
    r.take(1)?;
    for _ in 0..2 {
        if r.u8()? != 0 {
            r.skip_text()?;
        }
    }
    r.take(8)?; // Zoom
    r.skip_text()?;
    r.take(8)?; // Renderer PID and four actions

    Ok(Some((r.u8()? != 0, r.u8()? != 0)))
}
