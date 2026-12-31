use std::{
    fmt::Write as _,
    io::{Read, Write},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use aws_lc_rs::digest;
use serde_json::Value;
use tempfile::TempPath;
use ureq::Agent;

const SEARCH: &str = "https://addons.mozilla.org/api/v5/addons/search/";
const ZOTERO_UPDATES: &str =
    "https://www.zotero.org/download/connector/firefox/release/updates.json";
const ZOTERO_ID: &str = "zotero@chnm.gmu.edu";

pub(super) struct Addon {
    pub id: String,
    pub name: String,
    pub details: String,
    pub package: Package,
}

#[derive(Clone)]
pub(super) enum Package {
    Mozilla { url: String, hash: String },
    Zotero,
}

fn agent(seconds: u64) -> Agent {
    Agent::config_builder()
        .user_agent(concat!("Janua/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .max_redirects(0)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .new_agent()
}

fn translated(text: &Value) -> Option<&str> {
    text["en-US"]
        .as_str()
        .or_else(|| text[text["_default"].as_str()?].as_str())
}

fn mozilla(addon: &Value) -> Option<Addon> {
    let name = translated(&addon["name"])?;
    let version = &addon["current_version"];
    let file = &version["file"];
    let url = file["url"].as_str()?;
    let hash = file["hash"].as_str()?;
    if !url.starts_with("https://addons.mozilla.org/firefox/downloads/file/") {
        return None;
    }

    let author = addon["authors"][0]["name"]
        .as_str()
        .unwrap_or("Unknown author");
    let summary = translated(&addon["summary"]).unwrap_or_default();
    let version = version["version"].as_str()?;

    Some(Addon {
        id: addon["guid"].as_str()?.to_owned(),
        name: name.to_owned(),
        details: format!("{author}  ·  Version {version}  ·  Firefox Add-ons\n{summary}"),
        package: Package::Mozilla {
            url: url.to_owned(),
            hash: hash.to_owned(),
        },
    })
}

pub(super) fn search(query: &str) -> Result<Vec<Addon>> {
    let data: Value = agent(20)
        .get(SEARCH)
        .query("app", "firefox")
        .query("type", "extension")
        .query("lang", "en-US")
        .query("page_size", "15")
        .query("q", query)
        .call()?
        .body_mut()
        .read_json()?;
    let results = data["results"]
        .as_array()
        .context("Invalid Firefox Add-ons response.")?;

    Ok(results.iter().filter_map(mozilla).collect())
}

pub(in crate::ui::settings) fn download_by_id(id: &str) -> Result<TempPath> {
    if id == ZOTERO_ID {
        return Package::Zotero.download();
    }

    let data: Value = agent(20)
        .get(SEARCH)
        .query("app", "firefox")
        .query("type", "extension")
        .query("lang", "en-US")
        .query("guid", id)
        .call()?
        .body_mut()
        .read_json()?;
    let addon = data["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(mozilla)
        .find(|addon| addon.id == id)
        .context("Extension not available from Firefox Add-ons.")?;

    addon.package.download()
}

// Zotero distributes the Connector outside Firefox Add-ons.
pub(super) fn zotero(query: &str) -> Option<Addon> {
    if query.len() < 3 || !"zotero connector".starts_with(&query.to_ascii_lowercase()) {
        return None;
    }

    Some(Addon {
        id: ZOTERO_ID.to_owned(),
        name: "Zotero Connector".into(),
        details:
            "Zotero  ·  zotero.org\nSave references, articles and web pages to your Zotero library."
                .into(),
        package: Package::Zotero,
    })
}

fn zotero_release() -> Result<(String, String)> {
    let data: Value = agent(20)
        .get(ZOTERO_UPDATES)
        .call()?
        .body_mut()
        .read_json()?;
    let update = data["addons"][ZOTERO_ID]["updates"]
        .as_array()
        .and_then(|updates| updates.last())
        .context("No Zotero Connector release found.")?;

    let url = update["update_link"].as_str().unwrap_or_default();
    ensure!(
        url.starts_with("https://download.zotero.org/connector/firefox/release/"),
        "Unexpected Zotero download address."
    );

    let hash = update["update_hash"]
        .as_str()
        .context("Missing Zotero checksum.")?;

    Ok((url.to_owned(), hash.to_owned()))
}

impl Package {
    pub fn download(self) -> Result<TempPath> {
        let (url, hash) = match self {
            Self::Mozilla { url, hash } => (url, hash),
            Self::Zotero => zotero_release()?,
        };

        let response = agent(90).get(&url).call()?;
        ensure!(response.status() == 200, "Unexpected download response.");

        let mut reader = response
            .into_body()
            .into_with_config()
            .limit(100 * 1024 * 1024)
            .reader();
        let mut file = tempfile::Builder::new().suffix(".xpi").tempfile()?;
        let mut digest = digest::Context::new(&digest::SHA256);
        let mut buf = [0; 32 * 1024];
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }

            digest.update(&buf[..n]);
            file.write_all(&buf[..n])?;
        }

        let mut actual = String::from("sha256:");
        for b in digest.finish().as_ref() {
            write!(actual, "{b:02x}")?;
        }
        ensure!(hash == actual, "Extension checksum mismatch.");

        Ok(file.into_temp_path())
    }
}
