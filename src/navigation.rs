use anyhow::{Result, ensure};
use url::Url;

pub fn destination(text: &str) -> Result<String> {
    let text = text.trim();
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
        let mut search = Url::parse("https://duckduckgo.com/")?;
        search.query_pairs_mut().append_pair("q", text);
        search
    };
    ensure!(
        matches!(url.scheme(), "http" | "https" | "file") || url.as_str() == "about:blank",
        "Unsupported address scheme"
    );
    ensure!(
        url.username().is_empty() && url.password().is_none(),
        "Credentials in addresses are unsupported"
    );
    ensure!(url.as_str().len() < 60_000, "Address is too long");

    Ok(url.into())
}
