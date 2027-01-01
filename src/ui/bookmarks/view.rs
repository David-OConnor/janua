use std::collections::{HashMap, HashSet};

use eframe::{
    Storage,
    egui::{Pos2, Vec2},
};
use serde::{Deserialize, Serialize};

use super::{BookmarkUi, Bookmarks, Item, Location, columns, manager::Selection};

const KEY: &str = "bookmark_manager";

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
pub(super) struct Layout {
    pub position: Option<Pos2>,
    pub size: Option<Vec2>,
    pub maximized: bool,
    pub folder_scroll: f32,
    pub item_scroll: f32,
    #[serde(skip)]
    pub restore_folders: bool,
    #[serde(skip)]
    pub restore_items: bool,
}

#[derive(Deserialize, Serialize)]
pub(super) struct SavedView {
    folder: Place,
    collapsed: Vec<Place>,
    search: String,
    sort: Option<columns::Sort>,
    selected: Vec<Place>,
    anchor: Option<Place>,
    sidebar: bool,
    layout: Layout,
}

// Only synced items have IDs. Check local paths before restoring a selection.
#[derive(Deserialize, Serialize)]
enum Place {
    Id(String),
    Root(Location),
    Folder(Location, String),
    Link(Location, String),
    Separator(Location),
}

fn item_id(item: &Item) -> Option<&str> {
    let id = match item {
        Item::Folder { id, .. } => id,
        Item::Link(link) => &link.id,
        Item::Separator => return None,
    };

    (!id.is_empty()).then_some(id)
}

impl BookmarkUi {
    pub(in crate::ui) fn load(storage: Option<&dyn Storage>, data: &Bookmarks) -> Self {
        let mut state = Self::default();
        if let Some(view) = storage.and_then(|s| eframe::get_value(s, KEY)) {
            state.restore(view, data);
        }

        state
    }

    pub(in crate::ui) fn save(&self, storage: &mut dyn Storage, data: &Bookmarks) {
        eframe::set_value(storage, KEY, &self.snapshot(data));
    }

    pub(super) fn snapshot(&self, data: &Bookmarks) -> SavedView {
        let place = |loc: &Location| match data.item(loc) {
            Some(item) if let Some(id) = item_id(item) => Place::Id(id.to_owned()),
            Some(Item::Folder { title, .. }) => Place::Folder(loc.clone(), title.clone()),
            Some(Item::Link(link)) => Place::Link(loc.clone(), link.url.clone()),
            Some(Item::Separator) => Place::Separator(loc.clone()),
            None => Place::Root(loc.clone()),
        };

        SavedView {
            folder: place(&self.folder),
            collapsed: self.collapsed.iter().map(place).collect(),
            search: self.search.clone(),
            sort: self.sort,
            selected: self.selection.locations.iter().map(place).collect(),
            anchor: self.selection.anchor.as_ref().map(place),
            sidebar: self.selection.sidebar,
            layout: self.layout,
        }
    }

    pub(super) fn restore(&mut self, view: SavedView, data: &Bookmarks) {
        let mut ids = HashMap::new();
        data.visit(|parent, items| {
            for (i, item) in items.iter().enumerate() {
                if let Some(id) = item_id(item) {
                    ids.insert(id, parent.child(i));
                }
            }
        });

        let resolve = |place| match place {
            Place::Id(id) => ids.get(id.as_str()).cloned(),
            Place::Root(loc) => (loc.depth() == 0).then_some(loc),
            Place::Folder(loc, name) => {
                matches!(data.item(&loc), Some(Item::Folder { title, .. }) if *title == name)
                    .then_some(loc)
            }
            Place::Link(loc, url) => data
                .link(&loc)
                .is_some_and(|link| link.url == url)
                .then_some(loc),
            Place::Separator(loc) => {
                matches!(data.item(&loc), Some(Item::Separator)).then_some(loc)
            }
        };
        let folder =
            |loc: &Location| loc.depth() == 0 || data.item(loc).is_some_and(Item::is_folder);

        let current = resolve(view.folder).filter(folder);
        self.layout = view.layout;
        if current.is_none() && view.search.trim().is_empty() {
            self.layout.item_scroll = 0.;
        }
        self.layout.restore_folders = true;
        self.layout.restore_items = true;

        self.folder = current.unwrap_or_default();
        self.collapsed = view
            .collapsed
            .into_iter()
            .filter_map(resolve)
            .filter(folder)
            .collect();
        self.search = view.search;
        self.sort = view.sort;

        let mut selection = Selection::default();
        let mut selected = view.selected.into_iter().filter_map(resolve).peekable();
        if view.sidebar {
            if let Some(loc) = selected.next().filter(folder)
                && !loc.has_selected_parent(&self.collapsed)
            {
                selection = Selection::folder(&loc);
            }
        } else if selected.peek().is_some() || view.anchor.is_some() {
            let visible: HashSet<_> = self.rows(data).into_iter().map(|(loc, _)| loc).collect();
            let in_list = |loc: &Location| visible.contains(loc);
            selection.locations = selected.filter(in_list).collect();
            selection.anchor = view.anchor.and_then(resolve).filter(in_list);
        }

        self.selection = selection;
    }
}
