use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::ErrorKind,
    path::Path,
};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::{engine::logins, profile::write_atomic};

pub const REGISTRY: &str = "Web/data/Extensions/InstalledExtensions.json";
pub type Installed = BTreeMap<String, bool>;

pub fn allowed(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 255
        && !id.eq_ignore_ascii_case(logins::EXTENSION)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"@_+.-{}".contains(&b))
}

fn verified(entry: &Value) -> Result<Option<(&str, bool)>> {
    let id = entry["id"].as_str().context("Missing extension ID.")?;
    let removed = entry["removed"]
        .as_bool()
        .context("Missing extension status.")?;
    if removed || !allowed(id) || entry["verifiedId"].as_str() != Some(id) {
        return Ok(None);
    }

    let enabled = entry["enabled"]
        .as_bool()
        .context("Missing extension state.")?;

    Ok(Some((id, enabled)))
}

pub fn installed(profile: &Path) -> Result<Installed> {
    let bytes = match fs::read(profile.join(REGISTRY)) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Installed::new()),
        Err(err) => return Err(err.into()),
    };
    let registry: Value = serde_json::from_slice(&bytes)?;
    let entries = registry["extensionsV2"]
        .as_array()
        .context("Unknown extension registry.")?;
    let mut installed = Installed::new();
    for entry in entries {
        if let Some((id, enabled)) = verified(entry)? {
            ensure!(
                installed.insert(id.to_owned(), enabled).is_none(),
                "Duplicate extension ID."
            );
        }
    }

    Ok(installed)
}

// Report local changes since the last inventory. Preserve pending installs.
pub fn desired(remote: &Installed, seen: &Installed, local: &Installed) -> Installed {
    let mut next = remote.clone();
    for id in seen.keys() {
        if !local.contains_key(id) {
            next.remove(id);
        }
    }
    for (id, &enabled) in local {
        match seen.get(id) {
            None => {
                next.entry(id.clone()).or_insert(enabled);
            }
            Some(old) if *old != enabled => {
                next.insert(id.clone(), enabled);
            }
            _ => {}
        }
    }

    next
}

pub fn restart_needed(seen: &Installed, target: &Installed) -> bool {
    seen.iter().any(|(id, state)| target.get(id) != Some(state))
}

// Use Ladybird's pending-removal flag before starting the Hub. Leave grants and packages to it.
pub fn on_startup(profile: &Path, seen: &Installed, target: &Installed) -> Result<()> {
    if !restart_needed(seen, target) {
        return Ok(());
    }

    let path = profile.join(REGISTRY);
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("json.lock"))?;
    lock.try_lock().context("The extension registry is busy.")?;
    let mut registry: Value = serde_json::from_slice(&fs::read(&path)?)?;
    let entries = registry["extensionsV2"]
        .as_array_mut()
        .context("Unknown extension registry.")?;
    let mut changed = false;
    for entry in entries {
        let Some((id, enabled)) = verified(entry)? else {
            continue;
        };

        if seen.get(id) != Some(&enabled) {
            continue;
        }

        match target.get(id) {
            Some(state) if *state == enabled => continue,
            Some(state) => entry["enabled"] = Value::Bool(*state),
            None => entry["removed"] = Value::Bool(true),
        }
        changed = true;
    }
    if changed {
        write_atomic(&path, &serde_json::to_vec(&registry)?)?;
    }

    Ok(())
}
