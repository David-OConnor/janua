//! A relatively standard browsing history system.

use std::{collections::HashMap, path::PathBuf};

use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, Result, ToSql, params};
use serde::Serialize;
use url::Url;

use crate::{favicon::Favicon, navigation::saved_url};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub url: String,
    pub title: String,
    site_key: String,
    last_visited_time: i64,
    #[serde(rename = "faviconBase64Png")]
    pub icon: Option<Favicon>,
}

fn site_key(url: &str) -> String {
    Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default()
}

pub struct History {
    path: PathBuf,
    db: Option<Connection>,
    recent: Option<Vec<Entry>>,
}

impl History {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            db: None,
            recent: None,
        }
    }

    fn connection(&mut self) -> Result<&mut Connection> {
        if self.db.is_none() {
            let db = Connection::open(&self.path)?;
            db.execute_batch(
                "CREATE TABLE IF NOT EXISTS pages (
                    url TEXT PRIMARY KEY,
                    title TEXT NOT NULL,
                    folded_title TEXT NOT NULL,
                    visited_ns INTEGER NOT NULL,
                    icon TEXT
                );
                CREATE INDEX IF NOT EXISTS by_visit ON pages(visited_ns);
                CREATE TABLE IF NOT EXISTS bookmark_access (
                    url TEXT PRIMARY KEY,
                    visited_ns INTEGER NOT NULL
                );",
            )?;
            if !db.column_exists(None, "pages", "icon")? {
                db.execute("ALTER TABLE pages ADD COLUMN icon TEXT", [])?;
            }

            self.db = Some(db);
        }

        Ok(self.db.as_mut().unwrap())
    }

    pub fn record(
        &mut self,
        url: &str,
        title: &str,
        new_visit: bool,
        icon: Option<&Favicon>,
    ) -> Result<()> {
        if !url.starts_with("https://") && !url.starts_with("http://") {
            return Ok(());
        }

        let Ok(url) = saved_url(url) else {
            return Ok(());
        };

        let title: String = title.chars().take(256).collect();
        self.recent = None;
        let db = self.connection()?;
        if new_visit {
            db.execute(
                "INSERT INTO pages (url, title, folded_title, visited_ns, icon)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(url) DO UPDATE SET
                    title = excluded.title, folded_title = excluded.folded_title,
                    visited_ns = excluded.visited_ns, icon = coalesce(excluded.icon, icon)",
                params![
                    url,
                    title,
                    title.to_lowercase(),
                    Utc::now().timestamp_nanos_opt(),
                    icon.map(|icon| &icon.png),
                ],
            )?;
        } else {
            // A late title change must not revive a cleared visit.
            db.execute(
                "UPDATE pages SET title = ?2, folded_title = ?3 WHERE url = ?1",
                params![url, title, title.to_lowercase()],
            )?;
        }

        Ok(())
    }

    // Keep the requested URL even if the bookmark redirects.
    pub fn record_bookmark_access(&mut self, url: &str) -> Result<()> {
        self.connection()?.execute(
            "INSERT OR REPLACE INTO bookmark_access (url, visited_ns) VALUES (?1, ?2)",
            params![url, Utc::now().timestamp_nanos_opt()],
        )?;

        Ok(())
    }

    pub fn bookmark_times<'a>(
        &mut self,
        urls: impl Iterator<Item = &'a str>,
    ) -> Result<HashMap<&'a str, i64>> {
        if self.db.is_none() && !self.path.is_file() {
            return Ok(HashMap::new());
        }

        let tx = self.connection()?.transaction()?;
        let mut statement = tx.prepare_cached(
            "SELECT max(visited_ns) FROM (
                SELECT visited_ns FROM pages WHERE url = ?1
                UNION ALL
                SELECT visited_ns FROM bookmark_access WHERE url = ?1
            )",
        )?;
        let mut times = HashMap::new();
        for url in urls {
            if let Some(time) = statement.query_row([url], |row| row.get(0))? {
                times.insert(url, time);
            }
        }

        Ok(times)
    }

    pub fn set_icon(&mut self, url: &str, icon: &Favicon) -> Result<()> {
        let Some(db) = &self.db else {
            return Ok(());
        };

        if db.execute(
            "UPDATE pages SET icon = ?2 WHERE url = ?1 AND icon IS NOT ?2",
            params![url, icon.png],
        )? != 0
        {
            self.recent = None;
        }

        Ok(())
    }

    pub fn recent(&mut self) -> Result<&[Entry]> {
        if self.recent.is_none() {
            self.recent = Some(self.entries("", 0, 15)?);
        }

        Ok(self.recent.as_deref().unwrap())
    }

    pub fn revision(&self) -> u64 {
        self.db.as_ref().map_or(0, Connection::total_changes)
    }

    pub fn site_title(&mut self, origin: &str) -> Result<Option<String>> {
        if self.db.is_none() && !self.path.is_file() {
            return Ok(None);
        }

        // Prefer the home page, then the latest title from this exact origin.
        let home = format!("{origin}/");
        let end = format!("{home}{}", char::MAX);
        let mut stmt = self.connection()?.prepare_cached(
            "SELECT trim(title) FROM pages
             WHERE url BETWEEN ?1 AND ?2 AND trim(title) NOT IN ('', url)
             ORDER BY url = ?1 DESC, visited_ns DESC LIMIT 1",
        )?;

        stmt.query_row([home, end], |row| row.get(0)).optional()
    }

    pub fn entries(&mut self, query: &str, offset: u32, limit: u32) -> Result<Vec<Entry>> {
        let mut statement = self.connection()?.prepare_cached(
            "SELECT url, title, visited_ns, icon FROM pages
             WHERE ?1 = '' OR instr(lower(url), ?1) OR instr(folded_title, ?1)
             ORDER BY visited_ns DESC LIMIT ?2 OFFSET ?3",
        )?;

        statement
            .query_map(params![query.to_lowercase(), limit, offset], |row| {
                let url = row.get::<_, String>(0)?;

                Ok(Entry {
                    site_key: site_key(&url),
                    url,
                    title: row.get(1)?,
                    last_visited_time: row.get::<_, i64>(2)? / 1_000_000,
                    icon: row.get::<_, Option<String>>(3)?.map(Favicon::from_png),
                })
            })?
            .collect()
    }

    pub fn search(
        &mut self,
        query: &str,
        days: u32,
        limit: usize,
    ) -> Result<Vec<(String, String, i64)>> {
        let age = i64::from(days).saturating_mul(86_400_000_000_000);
        let since = Utc::now()
            .timestamp_nanos_opt()
            .unwrap_or_default()
            .saturating_sub(age);
        let mut statement = self.connection()?.prepare_cached(
            "SELECT url, title, visited_ns FROM pages
             WHERE visited_ns >= ?1 AND (instr(lower(url), ?2) OR instr(folded_title, ?2))
             ORDER BY visited_ns DESC LIMIT ?3",
        )?;

        statement
            .query_map(params![since, query, limit as i64], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect()
    }

    fn delete(&mut self, condition: &'static str, value: impl ToSql) -> Result<()> {
        self.recent = None;
        let tx = self.connection()?.transaction()?;
        for table in ["pages", "bookmark_access"] {
            tx.execute(&format!("DELETE FROM {table} WHERE {condition}"), [&value])?;
        }

        tx.commit()
    }

    pub fn remove(&mut self, url: &str, site: bool) -> Result<()> {
        if !site {
            return self.delete("url = ?1", url);
        }

        let host = site_key(url);
        if host.is_empty() {
            return Ok(());
        }

        // Match the full host, including visits over other ports and schemes.
        self.delete(
            "instr(url, 'https://' || ?1 || '/') = 1 OR instr(url, 'http://' || ?1 || '/') = 1
             OR instr(url, 'https://' || ?1 || ':') = 1 OR instr(url, 'http://' || ?1 || ':') = 1",
            host,
        )
    }

    pub fn clear(&mut self, since_ns: i64) -> Result<()> {
        if self.db.is_some() || self.path.is_file() {
            self.delete("visited_ns >= ?1", since_ns)?;
        }

        Ok(())
    }
}
