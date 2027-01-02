use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use eframe::egui::{
    self, Align2, Area, Color32, Frame, Id, Key, Order, Pos2, Rect, RichText, ScrollArea, Ui, Vec2,
    pos2, vec2,
};
use url::Url;
use zeroize::Zeroizing;

use super::{Icon, Manager, PasswordUi, button, field, icons, primary};
use crate::{
    engine::{
        Engine,
        logins::{Fill, Form, FormAction, Offer},
    },
    passwords::{Entry, Login},
    ui::{
        Tab,
        theme::{PRIMARY, palette},
    },
};

const LIFETIME: Duration = Duration::from_secs(90);

// Submitted credentials stay in the active prompt.
pub(in crate::ui) struct LoginForm {
    origin: String,
    offer: Offer,
    bounds: [f32; 4],
    dismissed: bool,
}

pub(super) struct Prompt {
    form: Form,
    since: Instant,
    unlocking: bool,
    checked: bool,
    reveal: bool,
    error: Option<String>,
}

fn matches_site(url: &str, origin: &str) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };

    let secure = url.scheme() == "https"
        || (url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1")));

    secure && url.origin().ascii_serialization() == origin
}

fn placement(page: Rect, bounds: [f32; 4], compact: bool) -> (Align2, Pos2, Vec2) {
    let [left, top, right, bottom] = bounds.map(|x| x.clamp(0., 1.));
    let fields = Rect::from_two_pos(
        page.lerp_inside(vec2(left, top)),
        page.lerp_inside(vec2(right, bottom)),
    );
    let page = page.shrink(8.);
    let gap = 12.;
    let width = if compact { 272_f32 } else { 352_f32 }.min(page.width());
    let height = page.height().min(if compact { 340. } else { 500. });
    let right = page.right() - fields.right() - gap;
    let left = fields.left() - page.left() - gap;
    let min_width = width.min(if compact { 220. } else { 290. });

    if right >= min_width {
        return (
            Align2::LEFT_TOP,
            fields.right_top() + vec2(gap, 0.),
            vec2(width.min(right), height),
        );
    }

    if left >= min_width {
        return (
            Align2::RIGHT_TOP,
            fields.left_top() - vec2(gap, 0.),
            vec2(width.min(left), height),
        );
    }

    let above = fields.top() - page.top() - gap;
    let below = page.bottom() - fields.bottom() - gap;
    let size = vec2(width, height.min(above.max(below).max(130.)));
    if above > below {
        return (
            Align2::CENTER_BOTTOM,
            pos2(fields.center().x, fields.top() - gap),
            size,
        );
    }

    (
        Align2::CENTER_TOP,
        pos2(fields.center().x, fields.bottom() + gap),
        size,
    )
}

impl PasswordUi {
    // A navigation can dismiss the unlock form while the user is still typing.
    pub(in crate::ui) fn page_keyboard(&mut self, ctx: &egui::Context) -> bool {
        if ctx.input(|i| i.pointer.any_pressed()) && !self.unlocking_site() {
            self.protect_typing = false;
        }

        !self.protect_typing
    }

    pub(in crate::ui) fn has_site_prompt(&self) -> bool {
        self.prompt.is_some()
    }

    pub(super) fn unlocking_site(&self) -> bool {
        self.prompt.as_ref().is_some_and(|p| p.unlocking)
    }

    pub(in crate::ui) fn dismiss_site(&mut self) {
        if let Some(prompt) = self.prompt.take()
            && prompt.unlocking
            && self.manager.is_none()
        {
            self.clear_unlock_form();
        }
    }

    pub(in crate::ui) fn close_site(&mut self, tab: &mut Tab) {
        if let Some(prompt) = &self.prompt
            && matches!(prompt.form.action, FormAction::Offer(_))
            && let Some(login) = &mut tab.login
        {
            login.dismissed = true;
        }

        self.dismiss_site();
    }

    pub(in crate::ui) fn site_event(&mut self, form: Form, tab: &mut Tab, active: bool) {
        match form.action {
            FormAction::Cancel { request } => {
                if tab
                    .login
                    .as_ref()
                    .is_some_and(|f| f.offer.request == request)
                {
                    tab.login = None;
                }
            }
            FormAction::Offer(offer) => {
                if let Some(login) = &mut tab.login
                    && login.offer.request == offer.request
                {
                    login.bounds = form.bounds;
                    login.offer = offer;

                    return;
                }

                tab.login = Some(LoginForm {
                    origin: form.origin,
                    offer,
                    bounds: form.bounds,
                    dismissed: false,
                });
            }
            FormAction::Used { request } => {
                let (Some(login), Some(manager)) = (&tab.login, &mut self.manager) else {
                    return;
                };

                if !active
                    || login.offer.request != request
                    || login.origin != form.origin
                    || !matches_site(&tab.url, &form.origin)
                {
                    return;
                }

                if let Some(id) = login.offer.filled
                    && let Err(err) = manager.mark_used(id)
                {
                    manager.error = Some(err.to_string());
                }
            }
            FormAction::Submit {
                ref username,
                ref password,
            } => {
                if !active
                    || self.unlocking_site()
                    || password.is_empty()
                    || username.len() > 4096
                    || !matches_site(&tab.url, &form.origin)
                {
                    return;
                }

                self.dismiss_site();
                self.prompt = Some(Prompt::new(form));
            }
        }
    }

    fn sync_offer(&mut self, tab: &Tab) {
        if let Some(prompt) = &mut self.prompt {
            let FormAction::Offer(offer) = &mut prompt.form.action else {
                return;
            };

            if let Some(login) = &tab.login
                && login.offer.request == offer.request
                && matches_site(&tab.url, &login.origin)
            {
                prompt.form.bounds = login.bounds;
                offer.filled = login.offer.filled;
                offer.autofill = login.offer.autofill && !prompt.checked;

                return;
            }

            self.dismiss_site();
        }

        let (Some(view), Some(login)) = (tab.view, &tab.login) else {
            return;
        };
        if self.opening.is_some() || login.dismissed || !matches_site(&tab.url, &login.origin) {
            return;
        }

        if let Some(manager) = &self.manager {
            if !manager.logins.iter().any(|entry| {
                entry.origin == login.origin
                    && (!login.offer.username_only || !entry.username.is_empty())
            }) {
                return;
            }
        } else if !self.path.exists() {
            return;
        }

        self.prompt = Some(Prompt::new(Form {
            view,
            origin: login.origin.clone(),
            bounds: login.bounds,
            action: FormAction::Offer(login.offer),
        }));
    }

    // The page and the prompt must never receive the same input.
    pub(in crate::ui) fn site_prompt(&mut self, ui: &Ui, engine: &Engine, tab: &mut Tab) -> bool {
        self.sync_offer(tab);
        let Some(mut prompt) = self.prompt.take() else {
            return false;
        };

        let ctx = ui.ctx();
        if !ctx.input(|i| i.focused) {
            prompt.reveal = false;
        }

        let escape = ctx.input(|i| i.key_pressed(Key::Escape));
        let timeout = LIFETIME.saturating_sub(prompt.since.elapsed());
        let choosing = matches!(prompt.form.action, FormAction::Offer(_));
        let timed = !choosing || prompt.unlocking;
        if Some(prompt.form.view) != tab.view || (timed && timeout.is_zero()) || escape {
            let capture = escape || prompt.unlocking;
            self.prompt = Some(prompt);
            self.close_site(tab);

            return capture;
        }

        if timed {
            ctx.request_repaint_after(timeout);
        }

        let mut capture = prompt.unlocking;
        if let Some(manager) = &mut self.manager {
            match prompt.check(manager) {
                Ok(true) => return capture,
                Ok(false) => {}
                Err(err) => prompt.error = Some(err.to_string()),
            }
        }

        let page = ui.available_rect_before_wrap();
        let compact = choosing && !prompt.unlocking;
        let (pivot, position, size) = placement(page, prompt.form.bounds, compact);
        let mut close = false;
        let panel = Area::new(Id::unique("site passwords"))
            .order(Order::Foreground)
            .pivot(pivot)
            .fixed_pos(position)
            .constrain_to(page.shrink(8.))
            .fade_in(false)
            .movable(false)
            .show(ctx, |ui| {
                Frame::popup(ui.style())
                    .fill(palette(ui).surface)
                    .stroke((1., palette(ui).line))
                    .corner_radius(11.)
                    .inner_margin(15)
                    .show(ui, |ui| {
                        ui.set_width(size.x - 32.);
                        ui.set_max_height(size.y - 32.);
                        ui.spacing_mut().item_spacing.y = 8.;
                        ui.spacing_mut().button_padding = vec2(12., 6.);
                        ui.visuals_mut().override_text_color = Some(palette(ui).ink);

                        ScrollArea::vertical().show(ui, |ui| {
                            close = prompt.header(ui);

                            if prompt.unlocking && self.manager.is_none() {
                                self.unlock_form(ui, !self.path.exists(), !self.protect_typing);
                                self.protect_typing = true;
                            } else {
                                match prompt.contents(
                                    ui,
                                    self.manager.as_mut(),
                                    engine,
                                    &mut capture,
                                ) {
                                    Ok(done) => close |= done,
                                    Err(err) => prompt.error = Some(err.to_string()),
                                }
                            }

                            if let Some(error) = &prompt.error {
                                ui.colored_label(ui.visuals().error_fg_color, error);
                            }
                        });
                    });
            });

        let rect = panel.response.rect;
        let (inside, click, pointer_event) = ctx.input(|i| {
            let inside = i.pointer.hover_pos().is_some_and(|pos| rect.contains(pos));
            let from_panel = i
                .pointer
                .press_origin()
                .is_some_and(|pos| rect.contains(pos));
            let scroll = i
                .events
                .iter()
                .any(|e| matches!(e, egui::Event::MouseWheel { .. }));

            let pointer_event = from_panel || (inside && (scroll || i.pointer.any_released()));

            (inside, i.pointer.any_pressed(), pointer_event)
        });
        close |= click && !inside && (!choosing || prompt.unlocking);

        if inside && click || (capture || pointer_event) && ctx.input(|i| !i.events.is_empty()) {
            prompt.since = Instant::now();
            if let Some(manager) = &mut self.manager {
                manager.activity = prompt.since;
            }
        }

        self.prompt = Some(prompt);
        if close {
            self.close_site(tab);
        }

        capture || pointer_event
    }
}

impl Prompt {
    fn new(form: Form) -> Self {
        Self {
            form,
            since: Instant::now(),
            unlocking: false,
            checked: false,
            reveal: false,
            error: None,
        }
    }

    // Check each offer or submission once the vault is unlocked.
    fn check(&mut self, manager: &mut Manager) -> Result<bool> {
        if self.checked {
            return Ok(false);
        }

        self.checked = true;
        let approved = std::mem::take(&mut self.unlocking);
        if let FormAction::Submit { username, password } = &self.form.action {
            let origin = &self.form.origin;
            if let Some(id) = account(manager, origin, username) {
                if manager.vault.entry(id)?.password != *password {
                    return Ok(false);
                }

                manager.mark_used(id)?;

                return Ok(true);
            }

            if approved {
                save(manager, None, origin, username, password)?;

                return Ok(true);
            }
        }

        Ok(false)
    }

    fn header(&self, ui: &mut Ui) -> bool {
        let close = ui
            .horizontal(|ui| {
                let (icon, _) = ui.allocate_exact_size(vec2(23., 23.), egui::Sense::hover());
                icons::draw(
                    ui.painter(),
                    icon.center(),
                    Icon::Key,
                    palette(ui).blue,
                    0.9,
                );
                ui.label(
                    RichText::new("Janua Passwords")
                        .strong()
                        .color(palette(ui).blue),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(24., 24.), egui::Sense::hover());

                    icons::button(ui, rect, Icon::Close, "Dismiss", true).clicked()
                })
                .inner
            })
            .inner;
        ui.label(RichText::new(&self.form.origin).strong().size(16.));

        close
    }

    fn contents(
        &mut self,
        ui: &mut Ui,
        manager: Option<&mut Manager>,
        engine: &Engine,
        capture: &mut bool,
    ) -> Result<bool> {
        let origin = &self.form.origin;
        match &mut self.form.action {
            FormAction::Offer(offer) => {
                if let Some(manager) = manager {
                    return choose(ui, manager, engine, origin, offer);
                }

                if primary(ui, "Unlock saved passwords") {
                    self.unlocking = true;
                }

                Ok(false)
            }
            FormAction::Submit { username, password } => {
                let edit = field(ui, "Username", username, false);
                *capture |= edit.has_focus() || edit.lost_focus();
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Password");
                    let value = if self.reveal {
                        password.as_str()
                    } else {
                        "••••••••"
                    };
                    ui.add(
                        egui::Label::new(RichText::new(value).monospace())
                            .selectable(false)
                            .wrap(),
                    );
                    super::manager::eye(ui, &mut self.reveal);
                });

                let id = manager
                    .as_ref()
                    .and_then(|manager| account(manager, origin, username));
                let (title, action) = if id.is_some() {
                    ("Update this saved password?", "Update")
                } else {
                    ("Save this password?", "Save")
                };
                ui.label(title);
                let (yes, no) = ui
                    .horizontal(|ui| (primary(ui, action), button(ui, "Not now")))
                    .inner;
                if yes {
                    if let Some(manager) = manager {
                        save(manager, id, origin, username, password)?;

                        return Ok(true);
                    }

                    self.unlocking = true;
                    self.reveal = false;
                }

                Ok(no)
            }
            FormAction::Cancel { .. } | FormAction::Used { .. } => Ok(true),
        }
    }
}

fn account(manager: &Manager, origin: &str, username: &str) -> Option<i64> {
    manager
        .logins
        .iter()
        .find(|login| login.origin == origin && login.username == username)
        .map(|login| login.id)
}

fn choose(
    ui: &mut Ui,
    manager: &mut Manager,
    engine: &Engine,
    origin: &str,
    offer: &Offer,
) -> Result<bool> {
    let mut logins: Vec<_> = manager
        .logins
        .iter()
        .filter(|login| {
            login.origin == origin && (!offer.username_only || !login.username.is_empty())
        })
        .collect();
    logins.sort_by_key(|login| std::cmp::Reverse((login.last_used, login.id)));

    let Some(first) = logins.first() else {
        ui.label("No saved logins for this site.");

        return Ok(false);
    };

    if offer.autofill {
        fill(manager, engine, offer, first, true)?;
    }

    ui.colored_label(
        palette(ui).muted,
        if offer.filled.is_some() {
            "Using saved login"
        } else if offer.username_only {
            "Choose a username"
        } else {
            "Choose a login"
        },
    );
    for login in logins {
        let name = if login.username.is_empty() {
            "(no username)"
        } else {
            &login.username
        };
        let button = if offer.filled == Some(login.id) {
            egui::Button::new(RichText::new(name).strong().color(Color32::WHITE)).fill(PRIMARY)
        } else {
            egui::Button::new(name)
        };
        if ui.add_sized([ui.available_width(), 32.], button).clicked() {
            fill(manager, engine, offer, login, false)?;
            manager.mark_used(login.id)?;

            return Ok(false);
        }
    }

    Ok(false)
}

fn fill(
    manager: &Manager,
    engine: &Engine,
    offer: &Offer,
    login: &Login,
    automatic: bool,
) -> Result<()> {
    let password = if offer.username_only {
        None
    } else {
        let entry = manager.vault.entry(login.id)?;
        ensure!(
            entry.origin == login.origin && entry.username == login.username,
            "This login changed."
        );

        Some(entry.password)
    };

    ensure!(
        engine.fill(Fill {
            request: offer.request,
            id: login.id,
            automatic,
            username: login.username.clone(),
            password,
        }),
        "Could not fill the login."
    );

    Ok(())
}

fn save(
    manager: &mut Manager,
    id: Option<i64>,
    origin: &str,
    username: &str,
    password: &Zeroizing<String>,
) -> Result<()> {
    let mut entry = if let Some(id) = id {
        let entry = manager.vault.entry(id)?;
        ensure!(
            entry.origin == origin && entry.username == username,
            "This login changed."
        );

        entry
    } else {
        Entry {
            origin: origin.to_owned(),
            username: username.to_owned(),
            ..Default::default()
        }
    };
    entry.password = password.clone();
    let saved = manager.vault.save(id, &entry)?;
    manager.vault.mark_used(saved)?;
    manager.refresh_site_login(saved)?;

    Ok(())
}
