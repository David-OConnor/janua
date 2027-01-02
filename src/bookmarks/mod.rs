//! State and logic for managing bookmarks of websites.  Includes bookmarked websites, folders
//! to store them in, and relevant structure.
//!
//! This is relatively standard, representing a bookmark system which has been prevalent in
//! web browsers for decades.

pub mod html;

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

use anyhow::{Result, ensure};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::favicon::Favicon;

pub(crate) const MAX_DEPTH: usize = 32;

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Serialize)]
pub struct Dates {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<i64>,
}

impl Dates {
    pub fn now() -> Self {
        let now = Utc::now().timestamp();

        Self {
            added: Some(now),
            modified: Some(now),
        }
    }
}

/// A bookmarked website. Includes selected metadata; a baseline of what is common in
/// other browsers, and our own adjustments (additions?) as required, e.g. for UI features.
#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Bookmark {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(alias = "title")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub page_title: String,
    pub url: String,
    #[serde(flatten)]
    pub dates: Dates,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Favicon>,
}

impl Bookmark {
    pub fn normalized_url(&self) -> Cow<'_, str> {
        // Older bookmarks may omit the slash after the host.
        if let Some((_, tail)) = self.url.split_once("://")
            && !tail.contains('/')
            && let Ok(url) = Url::parse(&self.url)
        {
            return Cow::Owned(url.into());
        }

        Cow::Borrowed(&self.url)
    }

    pub fn matches_url(&self, url: &str) -> bool {
        self.url == url
            || (url.strip_suffix('/') == Some(self.url.as_str()) && self.normalized_url() == url)
    }
}

/// An item to be displayed with bookmarks.
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Item {
    Link(Bookmark),
    /// A folder which holds sub-items (Bookmarks, folder etc).
    Folder {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        id: String,
        title: String,
        #[serde(flatten)]
        dates: Dates,
        children: Vec<Item>,
    },
    Separator,
}

impl Item {
    pub fn is_folder(&self) -> bool {
        matches!(self, Self::Folder { .. })
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Link(link) => &link.name,
            Self::Folder { title, .. } => title,
            Self::Separator => "Separator",
        }
    }

    pub fn display_name(&self) -> Cow<'_, str> {
        let name = self.name();
        if matches!(self, Self::Folder { children, .. } if children.is_empty()) {
            return Cow::Owned(format!("{name} (empty)"));
        }

        Cow::Borrowed(name)
    }

    pub fn url(&self) -> Option<&str> {
        match self {
            Self::Link(link) => Some(&link.url),
            _ => None,
        }
    }

    pub fn dates(&self) -> Dates {
        match self {
            Self::Link(link) => link.dates,
            Self::Folder { dates, .. } => *dates,
            Self::Separator => Dates::default(),
        }
    }

    fn stamp(&mut self, new: bool) {
        let dates = match self {
            Self::Link(link) => &mut link.dates,
            Self::Folder { dates, .. } => dates,
            Self::Separator => return,
        };

        dates.modified = Some(Utc::now().timestamp());
        if new {
            dates.added = dates.modified;
        }
    }

    /// Copies get new IDs on the next sync.
    pub fn duplicate(&self, dates: Dates) -> Self {
        match self {
            Self::Link(link) => Self::Link(Bookmark {
                id: String::new(),
                dates,
                ..link.clone()
            }),
            Self::Folder {
                title, children, ..
            } => Self::Folder {
                id: String::new(),
                title: title.clone(),
                dates,
                children: children.iter().map(|item| item.duplicate(dates)).collect(),
            },
            Self::Separator => Self::Separator,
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

#[derive(Clone, Debug, Deserialize, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize)]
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

    pub fn depth(&self) -> usize {
        self.indices.len()
    }

    pub fn has_selected_parent(&self, selected: &HashSet<Self>) -> bool {
        let mut parent = self.clone();
        while parent.indices.pop().is_some() {
            if selected.contains(&parent) {
                return true;
            }
        }

        false
    }

    fn shift_after_removal(&mut self, removed: &Self) {
        let (parent, index) = removed.split();
        if parent.contains(self)
            && let Some(i) = self.indices.get_mut(parent.depth())
            && *i > index
        {
            *i -= 1;
        }
    }

    /// Track a folder through a removal or move. The destination is after removal.
    pub fn relocated(mut self, sources: &[Self], destination: Option<&Self>) -> Option<Self> {
        for (offset, source) in sources.iter().enumerate().rev() {
            if source.contains(&self) {
                let (parent, index) = destination?.split();
                let mut moved = parent.child(index + offset);
                moved
                    .indices
                    .extend_from_slice(&self.indices[source.depth()..]);

                return Some(moved);
            }

            self.shift_after_removal(source);
        }

        if let Some(destination) = destination {
            let (parent, index) = destination.split();
            if parent.contains(&self)
                && let Some(i) = self.indices.get_mut(parent.depth())
                && *i >= index
            {
                *i += sources.len();
            }
        }

        Some(self)
    }

    fn root_name(&self) -> &'static str {
        if self.bar {
            "Bookmarks bar"
        } else {
            "Bookmarks menu"
        }
    }

    pub fn folder_name<'a>(&self, bookmarks: &'a Bookmarks) -> &'a str {
        bookmarks.item(self).map_or(self.root_name(), Item::name)
    }

    pub fn folder_caption<'a>(&self, bookmarks: &'a Bookmarks) -> Cow<'a, str> {
        bookmarks
            .item(self)
            .map_or(Cow::Borrowed(self.root_name()), Item::display_name)
    }

    pub fn label(&self, bookmarks: &Bookmarks) -> String {
        let mut label = self.root_name().to_owned();
        let mut items = if self.bar {
            &bookmarks.bar
        } else {
            &bookmarks.menu
        };

        for &i in &self.indices {
            if let Item::Folder {
                title, children, ..
            } = &items[i]
            {
                label.push_str(" / ");
                label.push_str(title);
                items = children;
            }
        }

        label
    }
}

impl Bookmarks {
    pub fn entries(&self, folder: &Location) -> &[Item] {
        match self.item(folder) {
            Some(Item::Folder { children, .. }) => children,
            _ if folder == &Location::BAR => &self.bar,
            _ if folder == &Location::MENU => &self.menu,
            _ => unreachable!("Location must point to a folder"),
        }
    }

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

    fn for_each_link_mut(&mut self, mut update: impl FnMut(&mut Bookmark)) {
        fn walk(items: &mut [Item], update: &mut impl FnMut(&mut Bookmark)) {
            for item in items {
                match item {
                    Item::Link(link) => update(link),
                    Item::Folder { children, .. } => walk(children, update),
                    Item::Separator => {}
                }
            }
        }

        walk(&mut self.bar, &mut update);
        walk(&mut self.menu, &mut update);
    }

    pub fn with_updated_links(
        &self,
        needs_update: impl Fn(&Bookmark) -> bool,
        update: impl Fn(&mut Bookmark),
    ) -> Option<Self> {
        fn any(items: &[Item], needs_update: &impl Fn(&Bookmark) -> bool) -> bool {
            items.iter().any(|item| match item {
                Item::Link(link) => needs_update(link),
                Item::Folder { children, .. } => any(children, needs_update),
                Item::Separator => false,
            })
        }

        if !any(&self.bar, &needs_update) && !any(&self.menu, &needs_update) {
            return None;
        }

        let mut data = self.clone();
        data.for_each_link_mut(|link| {
            if needs_update(link) {
                update(link);
            }
        });

        Some(data)
    }

    /// Restore local page titles and icons. Return the number of icons restored.
    pub fn restore_metadata(&mut self, source: &Self) -> usize {
        let origin = |url: &str| {
            Url::parse(url)
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https"))
                .map(|u| u.origin())
        };

        let mut titles = HashMap::new();
        let mut urls = HashMap::new();
        let mut sites = HashMap::new();
        source.visit(|_, items| {
            for item in items {
                let Item::Link(link) = item else { continue };
                if !link.page_title.is_empty() {
                    titles.insert(link.url.as_str(), &link.page_title);
                }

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

        let mut count = 0;
        self.for_each_link_mut(|link| {
            if link.page_title.is_empty()
                && let Some(title) = titles.get(link.url.as_str())
            {
                link.page_title.clone_from(title);
            }

            if link.icon.is_some() {
                return;
            }

            if let Some(icon) = urls
                .get(link.url.as_str())
                .copied()
                .or_else(|| *sites.get(&origin(&link.url)?)?)
            {
                link.icon = Some(icon.clone());
                count += 1;
            }
        });

        count
    }

    pub fn find(&self, url: &str) -> Option<Location> {
        fn search(items: &[Item], parent: &Location, url: &str) -> Option<Location> {
            for (i, item) in items.iter().enumerate() {
                match item {
                    Item::Link(link) if link.matches_url(url) => return Some(parent.child(i)),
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
        self.visit_branches(|folder, items| {
            visit(folder, items);

            true
        });
    }

    /// Return false to skip a folder's descendants.
    pub fn visit_branches<'a>(&'a self, mut visit: impl FnMut(&Location, &'a [Item]) -> bool) {
        fn walk<'a>(
            items: &'a [Item],
            parent: &Location,
            visit: &mut impl FnMut(&Location, &'a [Item]) -> bool,
        ) {
            if !visit(parent, items) {
                return;
            }

            for (i, item) in items.iter().enumerate() {
                if let Item::Folder { children, .. } = item {
                    walk(children, &parent.child(i), visit);
                }
            }
        }

        walk(&self.bar, &Location::BAR, &mut visit);
        walk(&self.menu, &Location::MENU, &mut visit);
    }

    fn entries_mut(&mut self, folder: &Location) -> &mut Vec<Item> {
        let mut items = if folder.bar {
            &mut self.bar
        } else {
            &mut self.menu
        };

        for (depth, &i) in folder.indices.iter().enumerate() {
            let Item::Folder {
                children, dates, ..
            } = &mut items[i]
            else {
                unreachable!("Location must point to a folder");
            };

            if depth + 1 == folder.depth() {
                dates.modified = Some(Utc::now().timestamp());
            }
            items = children;
        }

        items
    }

    pub fn remove(&mut self, location: &Location) -> Item {
        let (parent, index) = location.split();

        self.entries_mut(&parent).remove(index)
    }

    pub fn remove_items(&mut self, sources: &[Location], mut folder: Location) -> Location {
        for source in sources.iter().rev() {
            self.remove(source);
            if source.contains(&folder) {
                folder = source.split().0;
            } else {
                folder.shift_after_removal(source);
            }
        }

        folder
    }

    pub fn insert_items(&mut self, position: &Location, items: Vec<Item>) -> Result<()> {
        let (parent, index) = position.split();
        self.entries_mut(&parent).splice(index..index, items);

        self.check_depth()
    }

    /// Sources are in tree order, excluding children of selected folders.
    pub fn move_items(&mut self, sources: &[Location], mut position: Location) -> Result<Location> {
        let (folder, _) = position.split();
        ensure!(
            !sources.iter().any(|source| source.contains(&folder)),
            "Can't move a folder inside itself"
        );

        // Remove later siblings and nested items before their indices can shift.
        let mut items = Vec::with_capacity(sources.len());
        for source in sources.iter().rev() {
            let mut item = self.remove(source);
            item.stamp(false);
            items.push(item);
            position.shift_after_removal(source);
        }
        items.reverse();
        self.insert_items(&position, items)?;

        Ok(position)
    }

    pub fn put(
        &mut self,
        original: Option<&Location>,
        mut folder: Location,
        mut item: Item,
    ) -> Result<Location> {
        item.stamp(original.is_none());
        if let Some(source) = original {
            ensure!(
                !source.contains(&folder),
                "Can't move a folder inside itself"
            );
            let (parent, index) = source.split();

            if parent == folder {
                let old = &self.entries(&parent)[index];
                if old.name() == item.name() && old.url() == item.url() {
                    return Ok(folder);
                }

                self.entries_mut(&folder)[index] = item;

                return Ok(folder);
            }

            self.remove(source);
            folder.shift_after_removal(source);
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
