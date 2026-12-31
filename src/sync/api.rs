use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use ureq::Agent;
use zeroize::Zeroizing;

use super::Batch;

const URL: &str = "https://18.224.118.219/api/v1/janua/";

#[derive(Clone, Deserialize, Serialize)]
pub struct Login {
    pub username: String,
    pub token: Zeroizing<String>,
}

#[derive(Serialize)]
pub struct Credentials {
    pub username: String,
    pub password: Zeroizing<String>,
}

#[derive(Debug)]
pub struct Expired;

impl std::fmt::Display for Expired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sign in again to resume sync.")
    }
}

impl std::error::Error for Expired {}

fn post<T: DeserializeOwned>(path: &str, token: Option<&str>, data: &impl Serialize) -> Result<T> {
    let agent = Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .new_agent();
    let mut request = agent
        .post(format!("{URL}{path}/"))
        .content_type("application/json");
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }

    let body = Zeroizing::new(serde_json::to_vec(data)?);
    ensure!(
        body.len() <= 2_621_440,
        "Sync data exceeds the 2.5 MiB limit."
    );
    let mut response = request
        .send(body.as_slice())
        .context("Could not reach Janua Sync.")?;
    match response.status().as_u16() {
        200 => {}
        401 if token.is_some() => return Err(Expired.into()),
        413 => bail!("Sync data is too large."),
        429 => bail!("Too many sign-in attempts. Try again in a minute."),
        status => {
            if let Ok(body) = response
                .body_mut()
                .with_config()
                .limit(4096)
                .read_json::<serde_json::Value>()
                && let Some(error) = body["error"].as_str()
            {
                bail!("{error}");
            }

            bail!("Janua Sync returned HTTP {status}.");
        }
    }

    Ok(response
        .body_mut()
        .with_config()
        .limit(8 * 1024 * 1024)
        .read_json()?)
}

pub fn sign_in(credentials: Credentials, register: bool) -> Result<Login> {
    let path = if register {
        "auth/register"
    } else {
        "auth/login"
    };

    post(path, None, &credentials)
}

pub fn sign_out(token: &str) -> Result<()> {
    post::<serde_json::Value>("logout", Some(token), &serde_json::json!({}))?;

    Ok(())
}

pub fn sync(token: &str, batch: &Batch) -> Result<Batch> {
    post("sync", Some(token), batch)
}
