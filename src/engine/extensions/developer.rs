use std::{fs, path::Path, process::Command};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use super::{Group, Prompt};
use crate::{engine::logins, profile::DeveloperExtension};

fn read(folder: &Path) -> Result<(DeveloperExtension, Value)> {
    ensure!(
        folder.is_absolute() && folder.is_dir(),
        "Extension folder not found."
    );

    let file = folder.join("manifest.json");
    let bytes = fs::read(file).context("Cannot read manifest.json")?;
    let manifest: Value = serde_json::from_slice(&bytes).context("Invalid manifest.json")?;
    let name = manifest["name"].as_str().unwrap_or_default().trim();
    let version = manifest["version"].as_str().unwrap_or_default().trim();
    ensure!(
        matches!(manifest["manifest_version"].as_u64(), Some(2 | 3))
            && !name.is_empty()
            && !version.is_empty(),
        "Expected a WebExtension manifest with a name, version and manifest_version of 2 or 3."
    );

    let mut ids = ["browser_specific_settings", "applications"]
        .into_iter()
        .filter_map(|key| manifest[key]["gecko"]["id"].as_str());
    let id = ids.next();
    ensure!(
        id.is_none_or(|id| !id.eq_ignore_ascii_case(logins::EXTENSION)),
        "This ID belongs to Janua Passwords."
    );
    ensure!(
        ids.all(|other| Some(other) == id),
        "Conflicting extension IDs."
    );

    let extension = DeveloperExtension {
        folder: folder.to_owned(),
        name: name.to_owned(),
        id: id.map(str::to_owned),
    };

    Ok((extension, manifest))
}

fn permissions(manifest: &Value) -> Vec<Group> {
    fn strings(value: &Value) -> impl Iterator<Item = String> + '_ {
        value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
    }

    let mut groups = Vec::new();
    let collection = &manifest["browser_specific_settings"]["gecko"]["data_collection_permissions"];
    for (heading, value) in [
        ("Permissions", &manifest["permissions"]),
        ("Website access", &manifest["host_permissions"]),
        ("Data collection", &collection["required"]),
        ("Optional permissions", &manifest["optional_permissions"]),
        (
            "Optional website access",
            &manifest["optional_host_permissions"],
        ),
        ("Optional data collection", &collection["optional"]),
    ] {
        let lines: Vec<_> = strings(value).collect();
        if !lines.is_empty() {
            groups.push(Group {
                heading: heading.into(),
                lines,
            });
        }
    }

    let mut matches: Vec<_> = manifest["content_scripts"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|script| strings(&script["matches"]))
        .collect();
    if !matches.is_empty() {
        matches.sort();
        matches.dedup();
        groups.push(Group {
            heading: "Content scripts".into(),
            lines: matches,
        });
    }

    groups
}

pub fn review(
    path: &Path,
    configured: &[DeveloperExtension],
) -> Result<(DeveloperExtension, Prompt)> {
    ensure!(
        path.file_name().is_some_and(|name| name == "manifest.json"),
        "Choose manifest.json."
    );

    let folder = path.parent().context("Missing extension folder")?;
    let (extension, manifest) = read(folder)?;
    ensure!(
        !configured
            .iter()
            .any(|other| other.folder == folder
                || (extension.id.is_some() && extension.id == other.id)),
        "This developer extension is already listed."
    );

    let prompt = Prompt {
        title: format!("Load “{}” on startup?", extension.name),
        version: format!("Version {}", manifest["version"].as_str().unwrap()),
        intro: folder.display().to_string(),
        groups: permissions(&manifest),
        notice: "Janua will load this folder on every start, including future code and permission changes. Only add folders you trust.".into(),
        unsigned: true,
        accept: "Add",
        deny: "Cancel",
        ..Prompt::default()
    };

    Ok((extension, prompt))
}

pub(in crate::engine) fn load(cmd: &mut Command, extension: &DeveloperExtension) -> Result<()> {
    let (current, _) = read(&extension.folder)?;
    ensure!(
        current.id == extension.id,
        "The extension ID changed. Remove and add it again."
    );

    cmd.arg("--load-extension").arg(&extension.folder);

    Ok(())
}
