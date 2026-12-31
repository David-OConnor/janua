pub mod html;

use std::collections::HashMap;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::favicon::Favicon;

const MAX_DEPTH: usize = 32;

/// A bookmarked website.
#[derive(Clone, Deserialize, Serialize)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Favicon>,
}

/// An item to be displayed with bookmarks.
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Item {
    Link(Bookmark),
    /// A folder which holds sub-items (Bookmarks, folder etc).
    Folder { title: String, children: Vec<Item> },
    Separator,
}

impl Item {
    pub fn title(&self) -> &str {
        match self {
            Self::Link(link) => &link.title,
            Self::Folder { title, .. } => title,
            Self::Separator => "Separator",
        }
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(from = "BookmarkFile")]
pub struct Bookmarks {
    pub bar: Vec<Item>,
    pub menu: Vec<Item>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum BookmarkFile {
    Legacy(Vec<Bookmark>),
    Library { bar: Vec<Item>, menu: Vec<Item> },
}

impl From<BookmarkFile> for Bookmarks {
    fn from(file: BookmarkFile) -> Self {
        match file {
            BookmarkFile::Legacy(items) => Self {
                bar: items.into_iter().map(Item::Link).collect(),
                menu: Vec::new(),
            },
            BookmarkFile::Library { bar, menu } => Self { bar, menu },
        }
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct Location {
    bar: bool,
    indices: Vec<usize>,
}

impl Default for Location {
    fn default() -> Self {
        Self::BAR
    }
}

impl Location {
    pub const BAR: Self = Self {
        bar: true,
        indices: Vec::new(),
    };
    pub const MENU: Self = Self {
        bar: false,
        indices: Vec::new(),
    };

    pub fn child(&self, index: usize) -> Self {
        let mut child = self.clone();
        child.indices.push(index);

        child
    }

    pub fn split(&self) -> (Self, usize) {
        let mut parent = self.clone();
        let index = parent.indices.pop().expect("A bookmark must have a parent");

        (parent, index)
    }

    pub fn contains(&self, other: &Self) -> bool {
        self.bar == other.bar && other.indices.starts_with(&self.indices)
    }

    pub fn label(&self, bookmarks: &Bookmarks) -> String {
        let mut label = if self.bar {
            "Bookmarks bar"
        } else {
            "Bookmarks menu"
        }
        .to_owned();
        let mut items = if self.bar {
            &bookmarks.bar
        } else {
            &bookmarks.menu
        };

        for &i in &self.indices {
            if let Item::Folder { title, children } = &items[i] {
                label.push_str(" / ");
                label.push_str(title);
                items = children;
            }
        }

        label
    }
}

impl Bookmarks {
    pub fn item(&self, location: &Location) -> Option<&Item> {
        let (last, path) = location.indices.split_last()?;
        let mut items = if location.bar { &self.bar } else { &self.menu };
        for &i in path {
            let Item::Folder { children, .. } = items.get(i)? else {
                return None;
            };

            items = children;
        }

        items.get(*last)
    }

    pub fn link(&self, location: &Location) -> Option<&Bookmark> {
        match self.item(location)? {
            Item::Link(link) => Some(link),
            _ => None,
        }
    }

    pub fn update_icons(&mut self, mut update: impl FnMut(&Bookmark) -> Option<Favicon>) -> usize {
        fn walk(
            items: &mut [Item],
            update: &mut impl FnMut(&Bookmark) -> Option<Favicon>,
        ) -> usize {
            let mut count = 0;
            for item in items {
                match item {
                    Item::Link(link) => {
                        if let Some(icon) = update(link) {
                            link.icon = Some(icon);
                            count += 1;
                        }
                    }
                    Item::Folder { children, .. } => count += walk(children, update),
                    Item::Separator => {}
                }
            }

            count
        }

        walk(&mut self.bar, &mut update) + walk(&mut self.menu, &mut update)
    }

    pub fn restore_icons(&mut self, source: &Self) -> usize {
        let origin = |url: &str| {
            Url::parse(url)
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https"))
                .map(|u| u.origin())
        };

        let mut urls = HashMap::new();
        let mut sites = HashMap::new();
        source.visit(|_, items| {
            for item in items {
                let Item::Link(link) = item else { continue };
                let Some(icon) = &link.icon else { continue };

                urls.insert(link.url.as_str(), icon);
                if let Some(site) = origin(&link.url) {
                    let entry = sites.entry(site).or_insert(Some(icon));
                    if entry.is_some_and(|old| old.png != icon.png) {
                        *entry = None;
                    }
                }
            }
        });

        self.update_icons(|link| {
            if link.icon.is_some() {
                return None;
            }

            urls.get(link.url.as_str())
                .copied()
                .or_else(|| *sites.get(&origin(&link.url)?)?)
                .cloned()
        })
    }

    pub fn find(&self, url: &str) -> Option<Location> {
        fn search(items: &[Item], parent: &Location, url: &str) -> Option<Location> {
            for (i, item) in items.iter().enumerate() {
                match item {
                    Item::Link(link) if link.url == url => return Some(parent.child(i)),
                    Item::Folder { children, .. } => {
                        if let Some(found) = search(children, &parent.child(i), url) {
                            return Some(found);
                        }
                    }
                    _ => {}
                }
            }

            None
        }

        if url.is_empty() {
            return None;
        }

        search(&self.bar, &Location::BAR, url).or_else(|| search(&self.menu, &Location::MENU, url))
    }

    pub fn visit<'a>(&'a self, mut visit: impl FnMut(&Location, &'a [Item])) {
        fn walk<'a>(
            items: &'a [Item],
            parent: &Location,
            visit: &mut impl FnMut(&Location, &'a [Item]),
        ) {
            visit(parent, items);
            for (i, item) in items.iter().enumerate() {
                if let Item::Folder { children, .. } = item {
                    walk(children, &parent.child(i), visit);
                }
            }
        }

        walk(&self.bar, &Location::BAR, &mut visit);
        walk(&self.menu, &Location::MENU, &mut visit);
    }

    pub fn entries_mut(&mut self, folder: &Location) -> &mut Vec<Item> {
        let mut items = if folder.bar {
            &mut self.bar
        } else {
            &mut self.menu
        };

        for &i in &folder.indices {
            let Item::Folder { children, .. } = &mut items[i] else {
                unreachable!("Location must point to a folder");
            };
            items = children;
        }

        items
    }

    pub fn remove(&mut self, location: &Location) {
        let (parent, index) = location.split();
        self.entries_mut(&parent).remove(index);
    }

    pub fn put(
        &mut self,
        original: Option<&Location>,
        mut folder: Location,
        item: Item,
    ) -> Result<Location> {
        if let Some(source) = original {
            ensure!(
                !source.contains(&folder),
                "Can't move a folder inside itself"
            );
            let (parent, index) = source.split();

            if parent == folder {
                self.entries_mut(&folder)[index] = item;
                return Ok(folder);
            }

            self.remove(source);

            // Removing a sibling before the destination shifts its index.
            if parent.contains(&folder) && folder.indices[parent.indices.len()] > index {
                folder.indices[parent.indices.len()] -= 1;
            }
        }

        self.entries_mut(&folder).push(item);
        self.check_depth()?;

        Ok(folder)
    }

    fn check_depth(&self) -> Result<()> {
        let mut depth = 0;
        self.visit(|folder, _| depth = depth.max(folder.indices.len()));
        ensure!(depth <= MAX_DEPTH, "Too many nested folders");

        Ok(())
    }
}
