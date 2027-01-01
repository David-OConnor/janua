use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use url::Url;

pub const HISTORY: &str = "about:history";

const ENGINES: &[(&str, &str)] = &[
    ("Bing", "https://www.bing.com/search?q=%s"),
    ("Brave Search", "https://search.brave.com/search?q=%s"),
    ("DuckDuckGo", "https://duckduckgo.com/?q=%s"),
    ("Ecosia", "https://www.ecosia.org/search?q=%s"),
    ("Google", "https://www.google.com/search?q=%s"),
    ("Kagi", "https://kagi.com/search?q=%s"),
    ("Startpage", "https://www.startpage.com/sp/search?query=%s"),
    (
        "Wikipedia",
        "https://en.wikipedia.org/wiki/Special:Search?search=%s",
    ),
    ("Yahoo", "https://search.yahoo.com/search?p=%s"),
];

#[derive(Clone, Default, Deserialize, PartialEq, Serialize)]
pub struct SearchEngine {
    pub name: String,
    pub url: String,
}

#[derive(Clone, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct SearchSettings {
    pub engine: Option<String>,
    pub custom: Vec<SearchEngine>,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            engine: Some("DuckDuckGo".into()),
            custom: Vec::new(),
        }
    }
}

impl SearchSettings {
    pub fn engines(&self) -> impl Iterator<Item = (&str, &str)> {
        ENGINES.iter().copied().chain(
            self.custom
                .iter()
                .map(|e| (e.name.as_str(), e.url.as_str())),
        )
    }

    pub fn query_url(&self, text: &str) -> Result<String> {
        let (_, template) = self
            .engines()
            .find(|(name, _)| Some(*name) == self.engine.as_deref())
            .ok_or_else(|| {
                anyhow::anyhow!("Enter an address or choose a search engine in Settings.")
            })?;

        search_url(template, text.trim())
    }

    pub fn add(&mut self, engine: &SearchEngine) -> Result<()> {
        let name = engine.name.trim();
        ensure!(!name.is_empty(), "Enter a name.");
        ensure!(
            !name.eq_ignore_ascii_case("None")
                && !self.engines().any(|(n, _)| n.eq_ignore_ascii_case(name)),
            "That name is already in use."
        );

        let url = engine.url.trim();
        search_url(url, "test")?;
        self.custom.push(SearchEngine {
            name: name.into(),
            url: url.into(),
        });

        Ok(())
    }
}

fn search_url(template: &str, query: &str) -> Result<String> {
    let url = Url::parse(template)?;
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url[url::Position::BeforePath..].contains("%s")
            && !url[..url::Position::BeforePath].contains("%s"),
        "Use an HTTP or HTTPS URL with %s in the path or query."
    );

    let encoded = url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();
    let url = Url::parse(&template.replace("%s", &encoded.replace('+', "%20")))?;

    validate(url)
}

pub fn dictionary_url(text: &str) -> Result<String> {
    search_url("https://www.merriam-webster.com/dictionary/%s", text.trim())
}

pub fn destination(text: &str, search: Option<&SearchSettings>) -> Result<String> {
    let text = text.trim();
    if text.eq_ignore_ascii_case(HISTORY) {
        return Ok(HISTORY.into());
    }

    ensure!(
        !text.is_empty() && text.len() < 16_384,
        "Enter a shorter address or search"
    );

    let path = std::path::Path::new(text);
    if path.is_absolute() && path.is_file() {
        return Url::from_file_path(path)
            .map(String::from)
            .map_err(|_| anyhow::anyhow!("Invalid path"));
    }

    let host = text.split(['/', '?', '#']).next().unwrap_or_default();
    let local = matches!(host.split(':').next(), Some("localhost" | "127.0.0.1"))
        || host.starts_with("[::1]");
    let url = if text.contains("://") || text == "about:blank" || text.starts_with("file:") {
        Url::parse(text)?
    } else if !host.contains(char::is_whitespace)
        && (local || host.contains('.') || host.starts_with('['))
    {
        Url::parse(&format!(
            "{}://{text}",
            if local { "http" } else { "https" }
        ))?
    } else {
        let search = search.ok_or_else(|| anyhow::anyhow!("Enter a web address."))?;

        return search.query_url(text);
    };

    validate(url)
}

pub fn saved_url(text: &str) -> Result<String> {
    ensure!(text.len() < 16_384, "Address is too long");
    let url = validate(Url::parse(text)?)?;
    ensure!(url.len() < 16_384, "Address is too long");

    Ok(url)
}

pub fn same_site(current: &str, target: &str) -> bool {
    let (Ok(a), Ok(b)) = (Url::parse(current), Url::parse(target)) else {
        return false;
    };

    a.host() == b.host() && (a.has_host() || a.scheme() == b.scheme())
}

fn validate(url: Url) -> Result<String> {
    ensure!(
        matches!(url.scheme(), "http" | "https" | "file")
            || matches!(url.as_str(), "about:blank" | HISTORY),
        "Unsupported address scheme"
    );
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "Credentials in addresses are unsupported"
    );
    ensure!(url.as_str().len() < 60_000, "Address is too long");

    Ok(url.into())
}
