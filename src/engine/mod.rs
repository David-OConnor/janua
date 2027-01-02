//! This module establishes a connection at runtime between our program, and Ladybird's
//! libraries. It is the central interface.

mod clipboard;
mod downloads;
mod drag;
pub mod extensions;
mod history;
mod input;
pub mod logins;
mod lookup;
mod memory;
mod messages;
pub mod permissions;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod platform;
#[cfg(target_os = "macos")]
#[path = "macos/mod.rs"]
mod platform;
mod settings;
mod surface;
mod uploads;
mod wire;

use std::{
    collections::{HashMap, HashSet, VecDeque},
    env,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread,
};

use anyhow::{Context, Result, bail, ensure};
pub use clipboard::PasteMode;
pub use downloads::{Download, DownloadStatus};
use eframe::egui::{self, CursorIcon};
use extensions::menus::{ContextMenu, Menu};
pub use history::HistoryQuery;
pub use input::Input;
pub use memory::Discarded;
use messages::{client, server};
pub use settings::{CLEAR_DATA, PrivacySettings, TimeRangeMenu};
use surface::Surface;
pub use uploads::FilePicker;
use wire::{CLIENT, Packet, Reader, SERVER, Wire, header};

use crate::profile::DeveloperExtension;

const VERSION: &str = "2026.53.0";
const MAIN_WINDOW: u64 = 1;

pub enum Event {
    Created {
        request: u64,
        view: u64,
    },
    Open {
        url: String,
        navigation: Option<String>,
    },
    OpenPrivateWindow(String),
    Adopt {
        view: u64,
        opener: Option<u64>,
    },
    Activate(u64),
    Fullscreen(u64),
    ExitFullscreen(u64),
    Close(u64),
    UnloadReady(u64),
    Discard(u64, u64),
    Discarded(u64, Discarded),
    RestoreFailed(u64),
    Title(u64, String),
    Url(u64, String),
    Loading(u64, bool),
    UnhandledFind(u64),
    Find(u64, u64, Option<u64>),
    SelectedText(u64, String),
    State {
        view: u64,
        back: bool,
        forward: bool,
        muted: bool,
        media: permissions::Site,
    },
    Permission(permissions::Prompt),
    Cancel(u64),
    Visit {
        view: u64,
        url: String,
        title: String,
        new_visit: bool,
    },
    LoadHistory(u64, HistoryQuery),
    RemoveHistory {
        url: String,
        site: bool,
    },
    HistoryCleared(i64),
    DownloadStarted,
    DownloadPath(u64, PathBuf),
    FilePicker(u64, FilePicker),
    TimeRange(TimeRangeMenu),
    Hover(u64, String),
    Tooltip(u64, String),
    Favicon(u64, Option<egui::ColorImage>),
    Cursor(u64, CursorIcon),
    Crash(u64, bool),
    Form(logins::Form),
    Extension(extensions::Event),
    Notice(String),
}

#[derive(Clone, Copy)]
pub enum Action {
    Back,
    Forward,
    Reload,
    HardReload,
    Stop,
    ZoomIn,
    ZoomOut,
    ResetZoom,
    Copy,
    Cut,
    SelectAll,
    FindNext,
    FindPrevious,
    EndFind,
}

fn executable() -> PathBuf {
    if let Some(path) = env::var_os("JANUA_HUB") {
        return path.into();
    }

    #[cfg(windows)]
    let bundled = "ladybird/bin/ladybird-hub.exe";
    #[cfg(target_os = "linux")]
    let bundled = "ladybird/libexec/ladybird-hub";
    #[cfg(target_os = "macos")]
    let bundled = "../Helpers/Ladybird.app/Contents/MacOS/ladybird-hub";

    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let path = dir.join(bundled);
        if path.is_file() {
            return path;
        }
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

    #[cfg(target_os = "macos")]
    for base in [
        Some(PathBuf::from("/Applications")),
        dirs::home_dir().map(|home| home.join("Applications")),
    ]
    .into_iter()
    .flatten()
    {
        let path = base.join("Ladybird.app/Contents/MacOS/ladybird-hub");
        if path.is_file() {
            return path;
        }
    }

    "ladybird-hub".into()
}

enum Outgoing {
    Message(Vec<u8>),
    Theme {
        data: Vec<u8>,
        theme: Vec<u8>,
    },
    DropFiles {
        events: [Vec<u8>; 4],
        files: Vec<PathBuf>,
    },
    PickedFiles {
        request: u64,
        files: Vec<PathBuf>,
    },
}

pub struct Engine {
    private: bool,
    connection: thread::JoinHandle<()>,
    tx: Sender<Outgoing>,
    rx: Receiver<Result<Packet>>,
    forms: Receiver<Event>,
    fills: mpsc::SyncSender<logins::Fill>,
    surfaces: HashMap<u64, Surface>,
    pastes: VecDeque<clipboard::Paste>,
    next_request: u64,
    memory: memory::Memory,
    settings_change: u64,
    settings: Option<settings::HubSettings>,
    interface_dark: bool,
    system_dark: bool,
    website_theme: egui::ThemePreference,
    data_dialog: Option<u64>,
    history_pages: HashSet<u64>,
    downloads: Vec<Download>,
    pending_xpi: Option<tempfile::TempPath>,
    extension_closes: HashMap<u64, (u64, u64)>,
    pending_popups: HashMap<u64, extensions::PopupRequest>,
}

fn connect(
    profile: Option<&Path>,
    developer_extensions: &[DeveloperExtension],
    commands: Receiver<Outgoing>,
    deliver: impl Fn(Result<Packet>) -> bool,
    forms: mpsc::SyncSender<Event>,
    fills: Receiver<logins::Fill>,
    ctx: egui::Context,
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
            "Can't start {}. Extract the full Janua release or set JANUA_HUB to Ladybird {VERSION}.",
            path.display()
        )
    })?;
    ensure!(
        version.status.success(),
        "Can't start {} ({}). {}",
        path.display(),
        version.status,
        String::from_utf8_lossy(&version.stderr).trim()
    );

    let reported = String::from_utf8_lossy(&version.stdout);
    ensure!(
        reported.split_whitespace().last() == Some(VERSION),
        "Janua requires Ladybird {VERSION}. Found {}. Set JANUA_HUB to a matching Hub.",
        reported.trim()
    );

    let info: String = wire::ui_info(ctx.theme() == egui::Theme::Dark)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let mut cmd = Command::new(path);
    cmd.arg(format!("--ui-pid={}", std::process::id()))
        .arg(format!("--ui-info={info}"));

    let temporary;
    if let Some(profile) = profile {
        cmd.arg("--profile-path").arg(profile);
        if logins::start(&mut cmd, profile, forms.clone(), fills, ctx.clone()).is_err() {
            let _ = forms.send(Event::Notice(
                "Could not start website password integration.".into(),
            ));
            ctx.request_repaint();
        }
    } else {
        // The Hub's generated profile name can exceed its socket path limit.
        temporary = crate::profile::private_dir()?;
        cmd.arg("--profile-path")
            .arg(temporary.path())
            .arg("--disable-http-disk-cache");
    }

    for extension in developer_extensions {
        if let Err(err) = extensions::developer::load(&mut cmd, extension) {
            let _ = forms.send(Event::Notice(format!(
                "Could not load {}. {err:#}",
                extension.name
            )));
            ctx.request_repaint();
        }
    }

    let (mut child, mut reader, mut writer) = platform::spawn(&mut cmd)?;
    writer.send(&header(SERVER, server::INITIALIZE, 1), &[])?;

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

    let mut history = header(SERVER, server::ADD_WEB_UI_PAGE, 0);
    history.put("history");
    history.put("History");
    writer.send(&history, &[])?;
    writer.send(&header(SERVER, server::UI_DID_START, 0), &[])?;

    thread::spawn(move || {
        let report_error = |err: anyhow::Error| {
            let _ = forms.try_send(Event::Notice(format!("{err:#}")));
            ctx.request_repaint();
        };

        for command in commands {
            let result = match command {
                Outgoing::Message(data) => writer.send(&data, &[]),
                Outgoing::Theme { data, theme } => {
                    platform::theme(&theme).and_then(|handle| writer.send(&data, &[handle]))
                }
                Outgoing::PickedFiles { request, files } => {
                    match uploads::open_selection(request, &files) {
                        Ok(reply) => writer.send(&reply.bytes, &reply.handles),
                        Err(err) => {
                            report_error(err);
                            writer.send(&uploads::picker_reply(request, &[]), &[])
                        }
                    }
                }
                Outgoing::DropFiles { events, files } => {
                    let handles = match uploads::open_files(&files) {
                        Ok(handles) => handles,
                        Err(err) => {
                            report_error(err);
                            continue;
                        }
                    };

                    writer.send(&events[0], &handles).and_then(|_| {
                        events[1..]
                            .iter()
                            .try_for_each(|data| writer.send(data, &[]))
                    })
                }
            };

            if result.is_err() {
                break;
            }
        }
        writer.disconnect();
    });

    loop {
        let packet = reader.recv().context("Ladybird disconnected");
        if let Ok(packet) = &packet {
            let mut r = Reader(&packet.bytes);
            if r.u32()? == CLIENT {
                match r.u32()? {
                    // Ladybird only returns unhandled keys. Only Find needs a UI action.
                    client::FINISH_HANDLING_KEY_EVENT if input::is_find_key_down(r)? => {}
                    client::FINISH_HANDLING_KEY_EVENT..=client::RELEASE_INPUT
                    | client::ACCESSIBILITY_TREE_CHANGED..=client::ACCESSIBILITY_FOCUS_CHANGED => {
                        continue;
                    }
                    _ => {}
                }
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
    pub fn is_private(&self) -> bool {
        self.private
    }

    pub fn start(
        ctx: egui::Context,
        profile: Option<PathBuf>,
        developer_extensions: &[DeveloperExtension],
    ) -> Self {
        let private = profile.is_none();
        let developer_extensions = developer_extensions.to_vec();
        let (tx, commands) = mpsc::channel();
        let (events, rx) = mpsc::sync_channel(256);
        let (send_form, forms) = mpsc::sync_channel(16);
        let (fills, receive_fill) = mpsc::sync_channel(4);
        let interface_dark = ctx.theme() == egui::Theme::Dark;
        let system_dark = ctx.system_theme() == Some(egui::Theme::Dark);

        let connection = thread::spawn(move || {
            let deliver = |event| {
                let open = events.send(event).is_ok();
                ctx.request_repaint();

                open
            };

            if let Err(err) = connect(
                profile.as_deref(),
                &developer_extensions,
                commands,
                deliver,
                send_form,
                receive_fill,
                ctx.clone(),
            ) {
                deliver(Err(err));
            }
        });

        Self {
            private,
            connection,
            tx,
            rx,
            forms,
            fills,
            surfaces: HashMap::new(),
            pastes: VecDeque::new(),
            next_request: u64::MAX,
            memory: memory::Memory::default(),
            settings_change: 0,
            settings: None,
            interface_dark,
            system_dark,
            website_theme: egui::ThemePreference::System,
            data_dialog: None,
            history_pages: HashSet::new(),
            downloads: Vec::new(),
            pending_xpi: None,
            extension_closes: HashMap::new(),
            pending_popups: HashMap::new(),
        }
    }

    pub fn shutdown(self) {
        drop(self.tx);
        drop(self.rx);
        let _ = self.connection.join();
    }

    fn send(&self, data: Vec<u8>) {
        // A disconnected sender is reported through the receive side.
        let _ = self.tx.send(Outgoing::Message(data));
    }

    fn view(&self, id: u32, view: u64, args: impl FnOnce(&mut Vec<u8>)) {
        let mut bytes = header(SERVER, id, 0);
        bytes.put(view);
        args(&mut bytes);
        self.send(bytes);
    }

    // Main window tabs use IDs from the low end.
    fn request_id(&mut self) -> u64 {
        self.next_request -= 1;

        self.next_request
    }

    pub fn create(&self, request: u64, scale: f32) {
        let theme = wire::theme(self.system_dark);
        let data = wire::create(
            request,
            scale.into(),
            theme.len(),
            self.private,
            self.websites_dark(),
        );

        let _ = self.tx.send(Outgoing::Theme { data, theme });
    }

    pub fn attach(&mut self, view: u64) {
        self.surfaces.entry(view).or_default();
        self.view(server::SET_PRESENTS_FROM_CPU_MEMORY, view, |b| b.put(true)); // CPU-accessible backing stores
        self.report_history(view);
    }

    // Extensions need a window placement for sender.tab.id to identify the view.
    pub fn report_window(
        &self,
        views: &[Option<u64>],
        active: usize,
        size: [u32; 2],
        focused: bool,
        fullscreen: bool,
    ) {
        self.send_window_report(None, views, active, size, focused, fullscreen);
    }

    pub fn report_popup(&self, key: u64, view: u64, size: [u32; 2], focused: bool, closing: bool) {
        self.send_window_report(Some((key, closing)), &[Some(view)], 0, size, focused, false);
    }

    fn send_window_report(
        &self,
        popup: Option<(u64, bool)>,
        views: &[Option<u64>],
        active: usize,
        size: [u32; 2],
        focused: bool,
        fullscreen: bool,
    ) {
        let (key, closing) = popup.unwrap_or((MAIN_WINDOW, false));
        let mut data = header(SERVER, server::WINDOW_DID_REPORT, 0);
        data.put(key);
        data.put(popup.is_some());
        data.put(if fullscreen { 3u8 } else { 0 }); // WebView::WindowState
        data.put(focused);
        data.put(closing);
        data.put(0i32);
        data.put(0i32);
        data.put(size[0].max(1));
        data.put(size[1].max(1));
        data.put("");
        data.put(views.len() as u32);
        for view in views {
            data.put(view.is_some());
            if let Some(id) = view {
                data.put(*id);
            }
        }
        data.put(true);
        data.put(active as u32);
        data.put(false); // No move
        data.put(self.private);
        self.send(data);
    }

    pub fn close(&mut self, view: u64) {
        if self.data_dialog == Some(view) {
            self.data_dialog = None;
        }

        self.surfaces.remove(&view);
        self.end_unload(view);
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

    pub fn deny_fullscreen(&self, view: u64) {
        self.view(server::DENY_FULLSCREEN_WINDOW, view, |_| {});
    }

    pub fn exit_fullscreen(&self, view: u64) {
        self.view(server::EXIT_FULLSCREEN, view, |_| {});
    }

    pub fn set_fullscreen(&self, view: u64, fullscreen: bool) {
        // Web::ViewportIsFullscreen has Yes = 0 and No = 1.
        self.view(server::SET_IS_FULLSCREEN, view, |b| b.put(!fullscreen));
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

    fn release_navigation(&self, navigation: &str) {
        let mut data = header(SERVER, server::RELEASE_HELD_NAVIGATION, 0);
        wire::put_utf16(&mut data, navigation);
        self.send(data);
    }

    pub fn request_selected_text(&mut self, view: u64) -> u64 {
        let request = self.request_id();
        let mut data = header(SERVER, server::REQUEST_SELECTED_TEXT, request);
        data.put(view);
        self.send(data);

        request
    }

    pub fn find(&self, view: u64, query: &str, match_case: bool) {
        self.view(server::FIND_IN_PAGE, view, |b| {
            wire::put_utf16(b, query);
            b.put(u32::from(match_case));
        });
    }

    pub fn act(&self, view: u64, action: Action) {
        let id = match action {
            Action::Back | Action::Forward => server::TRAVERSE_THE_HISTORY_BY_DELTA,
            Action::Reload | Action::HardReload => server::RELOAD,
            Action::Stop => server::STOP_LOADING,
            Action::Cut => server::CUT_SELECTION,
            Action::Copy => server::COPY_SELECTION,
            Action::SelectAll => server::SELECT_ALL,
            Action::FindNext => server::FIND_IN_PAGE_NEXT_MATCH,
            Action::FindPrevious => server::FIND_IN_PAGE_PREVIOUS_MATCH,
            Action::EndFind => server::FIND_IN_PAGE_END,
            Action::ZoomIn => server::ZOOM_IN,
            Action::ZoomOut => server::ZOOM_OUT,
            Action::ResetZoom => server::RESET_ZOOM,
        };

        self.view(id, view, |b| match action {
            Action::Back => b.put(-1),
            Action::Forward => b.put(1),
            Action::Reload => b.put(false),
            Action::HardReload => b.put(true),
            _ => {}
        });
    }

    pub fn editing(&self, view: u64) -> bool {
        self.surfaces.get(&view).is_some_and(|s| s.editing)
    }

    pub fn texture(&mut self, view: u64, ctx: &egui::Context) -> Option<&egui::TextureHandle> {
        self.surfaces.get_mut(&view)?.texture(ctx)
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> Result<Option<Event>> {
        if let Ok(form) = self.forms.try_recv() {
            return Ok(Some(form));
        }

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

    pub fn fill(&self, fill: logins::Fill) -> bool {
        self.fills.try_send(fill).is_ok()
    }

    fn handle(&mut self, packet: Packet, ctx: &egui::Context) -> Result<Option<Event>> {
        let mut r = Reader(&packet.bytes);
        let endpoint = r.u32()?;
        let id = r.u32()?;
        let request = r.u64()?;

        if endpoint == SERVER && id == server::CREATE_VIEW_REPLY {
            let view = r.u64()?;
            if let Some(popup) = self.pending_popups.remove(&request) {
                return Ok(self.popup_created(request, view, popup));
            }

            ensure!(view != 0, "Ladybird could not create the tab");

            return Ok(Some(Event::Created { request, view }));
        }
        if endpoint == SERVER && id == server::REQUEST_SELECTED_TEXT_REPLY {
            return Ok(Some(Event::SelectedText(request, r.text()?)));
        }
        if endpoint == SERVER && id == server::VIEW_DESCRIPTION_REPLY {
            self.paste_boundary(request);

            return Ok(None);
        }
        if endpoint == SERVER
            && matches!(
                id,
                server::TAB_MENU_ITEMS_REPLY | server::EXTENSION_BUTTON_MENU_ITEMS_REPLY
            )
        {
            let menus = Menu::list(&mut r)?;

            return Ok(Some(Event::Extension(extensions::Event::MenuItems(
                request, menus,
            ))));
        }
        if endpoint == SERVER
            && let Some((original, view)) = self.extension_closes.remove(&request)
        {
            if id == server::CONFIRM_EXTENSION_CLOSE_REPLY && r.u8()? != 0 {
                return Ok(Some(Event::Extension(extensions::Event::Window(
                    original,
                    extensions::WindowRequest::Close(view),
                ))));
            }

            self.answer_window(original, Err("The tab was not closed"));
            return Ok(None);
        }
        if endpoint == SERVER {
            return self.memory_reply(id, request, r, !packet.handles.is_empty());
        }
        if endpoint != CLIENT {
            return Ok(None);
        }
        if (client::EXTENSION_SHORTCUTS_CHANGED..=client::CHOOSE_EXTENSION_TO_INSTALL).contains(&id)
        {
            return match self.extension_event(id, request, r, &packet.handles, ctx) {
                Ok(event) => Ok(Some(Event::Extension(event))),
                Err(err) => {
                    if request != 0 {
                        let mut reply = header(CLIENT, id + 1, request);
                        reply.put(false);
                        self.send(reply);
                    }

                    Ok(Some(Event::Notice(err.to_string())))
                }
            };
        }
        if id == u32::MAX && request != 0 {
            return Ok(Some(Event::Cancel(request)));
        }
        if id == client::WINDOW_REQUEST {
            return self.window_request(request, r, ctx.pixels_per_point());
        }
        if id == client::REQUEST_CONFIRM
            && let Ok(prompt) = extensions::Prompt::removal(request, Reader(r.0))
        {
            return Ok(Some(Event::Extension(extensions::Event::Prompt(prompt))));
        }
        if request != 0 {
            if id == client::APP_READ_CLIPBOARD_ITEM {
                self.clipboard_request(request);

                return Ok(None);
            }

            if id == client::REQUEST_PERMISSION {
                return match permissions::Prompt::read(request, r) {
                    Ok(prompt) => Ok(Some(Event::Permission(prompt))),
                    Err(_) => {
                        self.cancel_permission(request);

                        Ok(None)
                    }
                };
            }

            if id == client::APP_ASK_USER_FOR_DOWNLOAD_PATH {
                return Ok(Some(Event::DownloadPath(request, r.text()?.into())));
            }

            if id == client::REQUEST_FILE_PICKER {
                return match FilePicker::read(r) {
                    Ok(picker) => Ok(Some(Event::FilePicker(request, picker))),
                    Err(err) => {
                        self.answer_file_picker(request, Vec::new());

                        Ok(Some(Event::Notice(format!(
                            "Can't open file picker. {err}"
                        ))))
                    }
                };
            }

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
                client::REQUEST_ALERT => Some(&[]),
                client::APP_READ_CLIPBOARD_TEXT => Some(&[1, 0, 0, 0, 0]), // No ambient clipboard reads
                client::REQUEST_AUTHENTICATION => Some(&[0, 1, 0, 0, 0, 0]),
                _ => None,
            };
            let mut reply = header(CLIENT, if answer.is_some() { id + 1 } else { 0 }, request);
            reply.extend_from_slice(answer.unwrap_or_default());
            self.send(reply);

            return Ok(None);
        }

        match id {
            client::DOWNLOAD_ADDED | client::DOWNLOAD_UPDATED | client::DOWNLOAD_REMOVED => {
                return self.download_event(id, r).or_else(|err| {
                    let message = format!("Could not read download status. {err}");

                    Ok(Some(Event::Notice(message)))
                });
            }
            client::APP_OPEN_URL_IN_NEW_TAB
            | client::APP_OPEN_URL_IN_NEW_WINDOW
            | client::APP_OPEN_NAVIGATION_IN_NEW_TAB
            | client::APP_OPEN_NAVIGATION_IN_NEW_WINDOW => {
                let url = r.url()?;
                let mut navigation = None;
                if id >= client::APP_OPEN_NAVIGATION_IN_NEW_TAB && r.u8()? == 0 {
                    r.take(1)?; // History handling
                    if r.u8()? == 0 {
                        r.take(8)?; // Referrer policy and user involvement
                        navigation = Some(r.utf16()?);
                    }
                }

                if navigation.is_none()
                    && !url.starts_with("http://")
                    && !url.starts_with("https://")
                {
                    return Ok(None);
                }

                if matches!(
                    id,
                    client::APP_OPEN_URL_IN_NEW_TAB | client::APP_OPEN_NAVIGATION_IN_NEW_TAB
                ) {
                    return Ok(Some(Event::Open { url, navigation }));
                }

                // Both window messages end with IsPrivate. Private windows use a separate Hub.
                let private = r.0.last();
                if private == Some(&0)
                    && let Ok(url) = url::Url::parse(&url)
                {
                    self.open_window(url, navigation, ctx.pixels_per_point());

                    return Ok(None);
                }

                if let Some(id) = navigation {
                    self.release_navigation(&id);
                }

                return Ok(Some(if private == Some(&1) {
                    Event::OpenPrivateWindow(url)
                } else {
                    Event::Notice("Invalid window request.".into())
                }));
            }
            client::APP_SET_CLIPBOARD_TEXT => {
                ctx.copy_text(r.text()?);

                return Ok(None);
            }
            client::APP_INSERT_CLIPBOARD_ITEM => {
                // Selections can include HTML before the plain text.
                for _ in 0..r.u32()? {
                    let mime = r.text()?;
                    if r.u8()? != 0 {
                        break; // Unsupported binary representation
                    }

                    if mime == "text/plain" {
                        ctx.copy_text(r.text()?);
                        break;
                    }

                    r.skip_text()?;
                }

                return Ok(None);
            }
            client::APP_DID_CLEAR_HISTORY_SINCE => {
                return Ok(Some(Event::HistoryCleared(r.u64()? as i64)));
            }
            client::APP_OPEN_VIEW_IN_NEW_TAB => {
                return Ok(Some(Event::Adopt {
                    view: r.u64()?,
                    opener: None,
                }));
            }
            client::APP_DISPLAY_ERROR_DIALOG => return Ok(Some(Event::Notice(r.text()?))),
            client::SETTINGS_CHANGED => {
                self.settings_changed(r)?;

                return Ok(None);
            }
            client::WEB_UI_OPENED..=client::WEB_UI_CLOSED => {
                return self.history_event(id, r);
            }
            client::REFRESH_EXTENSION_MENU..=client::COMPOSITOR_LAYERS_CHANGE => {}
            _ => return Ok(None),
        }

        let view = r.u64()?;
        let event = match id {
            client::REQUEST_CONTEXT_MENU => {
                let request = r.u64()?;
                let Ok(menu) = ContextMenu::read(view, request, r) else {
                    self.hide_extension_menu(view, request);
                    return Ok(None);
                };

                // Windows and Linux omit the word under the pointer.
                if menu.lookup_text.is_none()
                    && !menu.can_copy
                    && (menu.page_actions || menu.link_url.is_some())
                    && let Some(surface) = self.surfaces.get_mut(&view)
                {
                    let scale = ctx.pixels_per_point() * surface.zoom.unwrap_or(1.);
                    surface.pending_word = Some((request, menu.position / scale));
                    self.view(server::REQUEST_ACCESSIBILITY_TREE, view, |_| {});
                }

                Event::Extension(extensions::Event::ContextMenu(menu))
            }
            client::ACCESSIBILITY_TREE_RECEIVED => {
                let Some((request, point)) = self
                    .surfaces
                    .get_mut(&view)
                    .and_then(|s| s.pending_word.take())
                else {
                    return Ok(None);
                };

                let Ok(Some(word)) = lookup::word_at(r, &packet.handles, point) else {
                    return Ok(None);
                };

                Event::Extension(extensions::Event::MenuWord(view, request, word))
            }
            client::REFRESH_EXTENSION_MENU => Event::Extension(extensions::Event::RefreshMenu(
                view,
                r.u64()?,
                Menu::read(&mut r)?,
            )),
            client::VISITED_PAGE | client::VISITED_PAGE_TITLE_CHANGE if !self.private => {
                let url = r.url()?;
                let new_visit = id == client::VISITED_PAGE;
                let title = if !new_visit || r.u8()? != 0 {
                    r.text()?
                } else {
                    String::new()
                };

                Event::Visit {
                    view,
                    url,
                    title,
                    new_visit,
                }
            }
            client::FAVICON_CHANGE => {
                // Keep the current icon if a replacement fails to decode.
                let Ok(image) = surface::favicon(&mut r, &packet.handles) else {
                    return Ok(None);
                };

                Event::Favicon(view, image)
            }
            client::OPEN_NEW_VIEW => Event::Adopt {
                view: r.u64()?,
                opener: Some(view),
            },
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
            client::FINISH_HANDLING_KEY_EVENT => Event::UnhandledFind(view),
            client::STATE_CHANGED => view_state(view, &mut r, self.surfaces.get_mut(&view))?,
            client::ACTIVATE_TAB | client::ACTIVATE_TAB_AND_WINDOW => Event::Activate(view),
            client::CLOSE => Event::Close(view),
            client::DISCARD => Event::Discard(view, r.u64()?),
            client::LINK_HOVER => Event::Hover(view, r.text()?),
            client::LINK_UNHOVER => Event::Hover(view, String::new()),
            client::ENTER_TOOLTIP_AREA => Event::Tooltip(view, r.text()?),
            client::LEAVE_TOOLTIP_AREA => Event::Tooltip(view, String::new()),
            client::TITLE_CHANGE => Event::Title(view, r.utf16()?),
            client::URL_CHANGE => {
                let url = r.text()?;
                if url == CLEAR_DATA {
                    self.data_dialog = Some(view);
                }

                Event::Url(view, url)
            }
            client::LOADING_STATE_CHANGE => Event::Loading(view, r.u8()? != 0),
            client::FIND_IN_PAGE => {
                let index = r.u64()?;
                let total = if r.u8()? != 0 { Some(r.u64()?) } else { None };

                Event::Find(view, index, total)
            }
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
            client::FULLSCREEN_WINDOW => Event::Fullscreen(view),
            client::EXIT_FULLSCREEN_WINDOW => Event::ExitFullscreen(view),
            client::CRASH_OVERLAY_STATE_CHANGE => Event::Crash(view, r.u8()? != 0),
            _ => return Ok(None),
        };

        Ok(Some(event))
    }
}

/// Hub::ViewState
fn view_state(view: u64, r: &mut Reader, surface: Option<&mut Surface>) -> Result<Event> {
    for index in 0..4 {
        if index >= 2 && r.u8()? == 0 {
            continue;
        }

        r.skip_url()?;
    }
    r.skip_utf16()?;
    r.skip_text()?; // Handle
    r.take(2)?;
    r.skip_text()?; // Failed URL
    r.take(1)?;
    for _ in 0..2 {
        if r.u8()? != 0 {
            r.skip_text()?;
        }
    }

    let zoom = f64::from_le_bytes(r.take(8)?.try_into()?) as f32;

    r.skip_text()?;
    r.take(8)?; // Renderer PID and four actions

    let back = r.u8()? != 0;
    let forward = r.u8()? != 0;
    r.take(3)?; // Node picker and translation flags
    for _ in 0..r.u32()? {
        r.skip_text()?;
        r.take(4)?;
        for _ in 0..r.u32()? {
            r.skip_text()?;
        }
    }

    if r.u8()? != 0 {
        r.skip_text()?;
    }

    r.u8()?; // Translation quality

    if r.u8()? != 0 {
        r.skip_text()?; // Content blocking site
    }

    r.u8()?;
    for _ in 0..r.u32()? {
        r.skip_text()?;
        r.skip_text()?;
    }

    let editing = r.u8()? != 0; // InputMethodState::is_enabled
    if let Some(surface) = surface {
        surface.zoom = Some(zoom);
        surface.editing = editing;
    }

    r.take(9)?; // Sensitive, cursor and anchor
    r.skip_utf16()?;
    r.skip_utf16()?;

    if r.u8()? != 0 {
        r.take(16)?; // Caret rect
    }

    r.u8()?; // Input mode
    let muted = r.u32()? == 0;

    Ok(Event::State {
        view,
        back,
        forward,
        muted,
        media: permissions::Site::read(r).unwrap_or_default(),
    })
}
