//! Private link between the bundled extension and the browser UI.
#[cfg(unix)]
#[path = "unix.rs"]
mod local;
#[cfg(windows)]
#[path = "windows.rs"]
mod local;

use std::{
    env, fs,
    io::{self, Read, Write},
    path::Path,
    process::Command,
    sync::mpsc::{Receiver, SyncSender},
    thread,
};

use anyhow::{Context, Result, ensure};
use eframe::egui;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::Event;

const HOST: &str = "org.janua.passwords";
pub(crate) const EXTENSION: &str = "passwords@janua.local";
const CHANNEL: &str = "JANUA_PASSWORD_CHANNEL";
const TOKEN: &str = "JANUA_PASSWORD_TOKEN";

#[derive(Deserialize)]
pub struct Form {
    pub view: u64,
    pub origin: String,
    #[serde(default)]
    pub bounds: [f32; 4],
    #[serde(flatten)]
    pub action: FormAction,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum FormAction {
    Offer(Offer),
    Cancel {
        request: u64,
    },
    Used {
        request: u64,
    },
    Submit {
        username: String,
        password: Zeroizing<String>,
    },
}

#[derive(Clone, Copy, Deserialize)]
pub struct Offer {
    pub request: u64,
    pub username_only: bool,
    pub autofill: bool,
    pub filled: Option<i64>,
}

#[derive(Serialize)]
pub struct Fill {
    pub request: u64,
    pub id: i64,
    pub automatic: bool,
    pub username: String,
    pub password: Option<Zeroizing<String>>,
}

// Ladybird starts this executable as its native messaging host with stdio pipes.
pub fn is_host() -> bool {
    env::var_os(CHANNEL).is_some() && env::args_os().nth(2).is_some_and(|id| id == EXTENSION)
}

pub fn relay() -> Result<()> {
    let (mut reader, mut writer) = local::connect(&env::var(CHANNEL)?)?;
    writer.write_all(env::var(TOKEN)?.as_bytes())?;

    thread::spawn(move || {
        let mut out = io::stdout().lock();
        let mut buffer = Zeroizing::new([0; 8192]);
        while let Ok(n) = reader.read(&mut *buffer) {
            if n == 0
                || out
                    .write_all(&buffer[..n])
                    .and_then(|_| out.flush())
                    .is_err()
            {
                break;
            }
        }
    });
    io::copy(&mut io::stdin().lock(), &mut writer)?;

    Ok(())
}

fn receive(mut reader: impl Read, events: &SyncSender<Event>, ctx: &egui::Context) -> Result<()> {
    loop {
        let mut len = [0; 4];
        reader.read_exact(&mut len)?;
        let len = u32::from_ne_bytes(len) as usize;
        ensure!(len <= 256 * 1024, "Oversized form message");

        let mut bytes = Zeroizing::new(vec![0; len]);
        reader.read_exact(&mut bytes)?;
        if let Ok(form) = serde_json::from_slice(&bytes) {
            if events.send(Event::Form(form)).is_err() {
                return Ok(());
            }

            ctx.request_repaint();
        }
    }
}

pub fn start(
    cmd: &mut Command,
    profile: &Path,
    events: SyncSender<Event>,
    fills: Receiver<Fill>,
    ctx: egui::Context,
) -> Result<()> {
    let dir = profile.join("JanuaPasswords");
    fs::create_dir_all(&dir)?;
    for (file, contents) in [
        ("manifest.json", include_str!("manifest.json")),
        ("background.js", include_str!("background.js")),
        ("forms.js", include_str!("forms.js")),
    ] {
        fs::write(dir.join(file), contents)?;
    }

    // Only this Hub sees our native messaging manifest.
    let config = profile.join("JanuaConfig");
    let hosts = config.join("Ladybird/NativeMessagingHosts");
    fs::create_dir_all(&hosts)?;
    let manifest = serde_json::json!({
        "name": HOST,
        "description": "Janua Passwords",
        "type": "stdio",
        "path": env::current_exe()?.to_str().context("Invalid executable path")?,
        "allowed_extensions": [EXTENSION]
    });
    fs::write(hosts.join(format!("{HOST}.json")), manifest.to_string())?;

    let listener = local::Listener::new()?;
    let token = format!("{:032x}", rand::random::<u128>());
    let config_home = if cfg!(windows) {
        "APPDATA"
    } else if cfg!(target_os = "macos") {
        "XDG_DATA_HOME"
    } else {
        "XDG_CONFIG_HOME"
    };
    cmd.arg("--load-extension")
        .arg(dir)
        .env(config_home, config)
        .env(CHANNEL, listener.name())
        .env(TOKEN, &token);

    thread::spawn(move || {
        let run = || -> Result<()> {
            let (mut reader, mut writer) = listener.accept()?;
            let mut hello = [0; 32];
            reader.read_exact(&mut hello)?;
            ensure!(hello == token.as_bytes(), "Invalid native host");

            thread::spawn(move || {
                for fill in fills {
                    let Ok(bytes) = serde_json::to_vec(&fill).map(Zeroizing::new) else {
                        continue;
                    };
                    let len = (bytes.len() as u32).to_ne_bytes();
                    if writer
                        .write_all(&len)
                        .and_then(|_| writer.write_all(&bytes))
                        .is_err()
                    {
                        break;
                    }
                }
            });

            receive(reader, &events, &ctx)
        };

        if run().is_err() {
            let _ = events.send(Event::Notice(
                "Website password integration disconnected.".into(),
            ));
            ctx.request_repaint();
        }
    });

    Ok(())
}
