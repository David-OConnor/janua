/// State and logic for managing bookmarks of websites. This is relatively
/// standard, representing a bookmark system which has been prevalent in web browsers
/// for decades.
use std::{cell::RefCell, fmt::Write};

use anyhow::{Result, ensure};
use html5ever::tokenizer::{
    BufferQueue, CharacterTokens, EndTag, StartTag, Tag, TagToken, Token, TokenSink,
    TokenSinkResult, Tokenizer,
};

use super::{Bookmark, Bookmarks, Dates, Item, MAX_DEPTH};
use crate::{favicon::Favicon, navigation::saved_url};

#[derive(Default)]
struct Parser {
    lists: Vec<Vec<Item>>,
    toolbar: Option<usize>,
    text: String,
    tag: Option<Tag>,
    imported: usize,
    skipped: usize,
    too_deep: bool,
    finished: bool,
}

impl Parser {
    fn finish_list(&mut self) {
        if self.lists.len() < 2 {
            self.finished = true;
            return;
        }

        let list = self.lists.pop().unwrap();
        let parent = self.lists.last_mut().unwrap();
        if let Some(Item::Folder { children, .. }) = parent.last_mut() {
            children.extend(list);
        } else {
            parent.extend(list);
        }
    }

    fn finish_item(&mut self) {
        let Some(tag) = self.tag.take() else {
            return;
        };

        let title = self.text.trim();
        let attribute = |key: &str| {
            tag.attrs
                .iter()
                .find(|attr| &*attr.name.local == key)
                .map(|attr| attr.value.as_ref())
        };
        let timestamp = |key| {
            let time = attribute(key)?.parse::<i64>().ok()?;

            (time > 0 && chrono::DateTime::from_timestamp(time, 0).is_some()).then_some(time)
        };
        let dates = Dates {
            added: timestamp("add_date"),
            modified: timestamp("last_modified"),
        };
        let root = self.lists.len() == 1;
        let items = self.lists.last_mut().unwrap();

        if &*tag.name == "h3" {
            if root
                && attribute("personal_toolbar_folder")
                    .is_some_and(|v| !v.eq_ignore_ascii_case("false"))
            {
                self.toolbar = Some(items.len());
            }

            items.push(Item::Folder {
                id: String::new(),
                dates,
                title: if title.is_empty() {
                    "Untitled folder"
                } else {
                    title
                }
                .to_owned(),
                children: Vec::new(),
            });
        } else if let Some(url) = attribute("href").and_then(|href| saved_url(href).ok()) {
            items.push(Item::Link(Bookmark {
                dates,
                name: if title.is_empty() {
                    url.clone()
                } else {
                    title.to_owned()
                },
                url,
                icon: attribute("icon")
                    .and_then(Favicon::from_data_url)
                    .or_else(|| attribute("icon_uri").and_then(Favicon::from_data_url)),
                ..Default::default()
            }));
            self.imported += 1;
        } else {
            self.skipped += 1;
        }

        self.text.clear();
    }

    fn process_token(&mut self, token: Token) -> TokenSinkResult<()> {
        if self.too_deep || self.finished {
            return TokenSinkResult::Continue;
        }

        match token {
            TagToken(tag) => match (tag.kind, tag.name.as_ref()) {
                (StartTag, "dl") => {
                    self.finish_item();
                    self.lists.push(Vec::new());
                    self.too_deep = self.lists.len() > MAX_DEPTH + 2;
                }
                _ if self.lists.is_empty() => {}
                (EndTag, "dl") => {
                    self.finish_item();
                    self.finish_list();
                }
                (StartTag, "a" | "h3") => {
                    self.finish_item();
                    self.tag = Some(tag);
                }
                (EndTag, "a" | "h3") | (StartTag, "dt" | "dd") => self.finish_item(),
                (StartTag, "hr") => {
                    self.finish_item();
                    self.lists.last_mut().unwrap().push(Item::Separator);
                }
                _ => {}
            },
            CharacterTokens(text) if self.tag.is_some() => self.text.push_str(&text),
            _ => {}
        }

        TokenSinkResult::Continue
    }
}

struct Sink(RefCell<Parser>);

impl TokenSink for Sink {
    type Handle = ();

    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        self.0.borrow_mut().process_token(token)
    }
}

pub fn import(html: &str, bookmarks: &mut Bookmarks) -> Result<String> {
    let input = BufferQueue::default();
    input.push_back(html.into());
    let tokenizer = Tokenizer::new(Sink(RefCell::default()), Default::default());
    let _ = tokenizer.feed(&input);
    tokenizer.end();

    let mut parser = tokenizer.sink.0.into_inner();
    ensure!(!parser.too_deep, "Too many nested folders");
    parser.finish_item();
    while parser.lists.len() > 1 {
        parser.finish_list();
    }

    let mut root = parser.lists.pop().unwrap_or_default();
    ensure!(
        !root.is_empty(),
        "No supported bookmarks found in this file"
    );

    // Ladybird exports the bar directly. Firefox puts it in a marked folder.
    if let Some(i) = parser.toolbar {
        if let Item::Folder { children, .. } = root.remove(i) {
            bookmarks.bar.extend(children);
        }
        bookmarks.menu.extend(root);
    } else {
        bookmarks.bar.extend(root);
    }
    bookmarks.check_depth()?;

    let mut message = format!("Imported {} bookmarks.", parser.imported);
    if parser.skipped != 0 {
        write!(
            message,
            " Skipped {} unsupported addresses.",
            parser.skipped
        )?;
    }

    Ok(message)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn write_items(out: &mut String, items: &[Item], depth: usize) {
    fn write_dates(out: &mut String, dates: Dates) {
        if let Some(added) = dates.added {
            write!(out, " ADD_DATE=\"{added}\"").unwrap();
        }
        if let Some(modified) = dates.modified {
            write!(out, " LAST_MODIFIED=\"{modified}\"").unwrap();
        }
    }

    let indent = "    ".repeat(depth);

    for item in items {
        match item {
            Item::Link(link) => {
                write!(out, "{indent}<DT><A HREF=\"{}\"", escape(&link.url)).unwrap();
                write_dates(out, link.dates);
                if let Some(icon) = &link.icon {
                    write!(out, " ICON=\"data:image/png;base64,{}\"", escape(&icon.png)).unwrap();
                }
                writeln!(out, ">{}</A>", escape(&link.name)).unwrap();
            }
            Item::Folder {
                title,
                children,
                dates,
                ..
            } => {
                write!(out, "{indent}<DT><H3").unwrap();
                write_dates(out, *dates);
                writeln!(out, ">{}</H3>\n{indent}<DL><p>", escape(title)).unwrap();
                write_items(out, children, depth + 1);
                writeln!(out, "{indent}</DL><p>").unwrap();
            }
            Item::Separator => writeln!(out, "{indent}<HR>").unwrap(),
        }
    }
}

pub fn export(bookmarks: &Bookmarks) -> String {
    let mut html = String::from(
        r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
<META HTTP-EQUIV="Content-Type" CONTENT="text/html; charset=UTF-8">
<TITLE>Bookmarks</TITLE>
<H1>Bookmarks</H1>
<DL><p>
    <DT><H3 PERSONAL_TOOLBAR_FOLDER="true">Bookmarks bar</H3>
    <DL><p>
"#,
    );
    write_items(&mut html, &bookmarks.bar, 2);
    html.push_str("    </DL><p>\n");
    write_items(&mut html, &bookmarks.menu, 1);
    html.push_str("</DL><p>\n");

    html
}
