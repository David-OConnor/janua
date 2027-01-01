use std::collections::{HashMap, HashSet, VecDeque};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    bookmarks::{Bookmark, Bookmarks, Dates, Item, MAX_DEPTH},
    navigation::saved_url,
    profile::Store,
};

#[derive(Clone, Copy, Deserialize, Hash, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Link,
    Folder,
    Separator,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Row {
    id: String,
    parent: String,
    kind: Kind,
    title: String,
    url: String,
    // Keep dates local when matching IDs.
    #[serde(skip)]
    dates: Dates,
}

impl PartialEq for Row {
    fn eq(&self, other: &Self) -> bool {
        // Only fields in the v1 payload count as edits.
        self.id == other.id
            && self.parent == other.parent
            && self.kind == other.kind
            && self.title == other.title
            && self.url == other.url
    }
}

pub fn capture(store: &mut Store<Bookmarks>) -> Result<Vec<Row>> {
    fn assign(items: &mut [Item]) {
        for item in items {
            let id = match item {
                Item::Link(link) => &mut link.id,
                Item::Folder { id, children, .. } => {
                    assign(children);

                    id
                }
                Item::Separator => continue,
            };
            if id.is_empty() {
                *id = format!("{:032x}", rand::random::<u128>());
            }
        }
    }

    fn walk(items: &[Item], parent: &str, rows: &mut Vec<Row>) {
        let mut separators = 0;
        for item in items {
            let (id, kind, url) = match item {
                Item::Link(link) => (link.id.clone(), Kind::Link, link.url.clone()),
                Item::Folder { id, .. } => (id.clone(), Kind::Folder, String::new()),
                Item::Separator => {
                    separators += 1;

                    (
                        format!("{parent}.{separators}"),
                        Kind::Separator,
                        String::new(),
                    )
                }
            };
            rows.push(Row {
                id,
                parent: parent.to_owned(),
                kind,
                title: item.name().to_owned(),
                url,
                dates: item.dates(),
            });

            if let Item::Folder { id, children, .. } = item {
                walk(children, id, rows);
            }
        }
    }

    ensure!(
        store.writable,
        "Repair bookmarks.json before syncing bookmarks."
    );
    let mut missing = false;
    store.data.visit(|_, items| {
        missing |= items.iter().any(|item| match item {
            Item::Link(link) => link.id.is_empty(),
            Item::Folder { id, .. } => id.is_empty(),
            Item::Separator => false,
        });
    });
    if missing {
        let mut library = store.data.clone();
        assign(&mut library.bar);
        assign(&mut library.menu);
        store.save(library)?;
    }

    let mut rows = Vec::new();
    walk(&store.data.bar, "bar", &mut rows);
    walk(&store.data.menu, "menu", &mut rows);
    validate(&rows)?;

    Ok(rows)
}

pub fn validate(rows: &[Row]) -> Result<()> {
    let mut folders = HashMap::from([("bar", 0), ("menu", 0)]);
    let mut ids = HashSet::new();
    for row in rows {
        let Some(&depth) = folders.get(row.parent.as_str()) else {
            anyhow::bail!("Invalid bookmark parent.");
        };

        ensure!(
            ids.insert(&row.id) && !matches!(row.id.as_str(), "" | "bar" | "menu"),
            "Invalid bookmark ID."
        );
        match row.kind {
            Kind::Link => {
                saved_url(&row.url)?;
            }
            Kind::Folder => {
                ensure!(depth < MAX_DEPTH, "Too many nested folders.");
                folders.insert(row.id.as_str(), depth + 1);
            }
            Kind::Separator => {}
        }
    }

    Ok(())
}

// Match independent imports one-to-one. After first sync, only match new folders
// created on both computers when one copy is empty.
fn match_additions(base: Option<&[Row]>, local: &mut [Row], remote: &[Row]) {
    fn key(row: &Row) -> (String, Kind, String) {
        let text = if row.kind == Kind::Link {
            &row.url
        } else {
            &row.title
        };

        (row.parent.clone(), row.kind, text.clone())
    }

    // An agreed empty collection is different from a first import.
    let eligible = |r: &Row| base.is_none() || r.kind == Kind::Folder;
    let mut known: HashSet<_> = base.unwrap_or_default().iter().map(|r| &r.id).collect();
    if !local.iter().any(|r| eligible(r) && !known.contains(&r.id)) {
        return;
    }

    let present: HashSet<_> = local.iter().map(|r| &r.id).collect();
    let mut candidates = HashMap::<_, VecDeque<_>>::new();
    for row in remote {
        if present.contains(&row.id) {
            known.insert(&row.id);
        } else if eligible(row) && !known.contains(&row.id) {
            candidates.entry(key(row)).or_default().push_back(&row.id);
        }
    }

    if candidates.is_empty() {
        return;
    }

    let mut populated = HashSet::new();
    if let Some(base) = base {
        // Skip ambiguous siblings and established names.
        for rows in [base, &*local, remote] {
            let mut names = HashSet::new();
            for row in rows.iter().filter(|r| r.kind == Kind::Folder) {
                if known.contains(&row.id) || !names.insert((&row.parent, &row.title)) {
                    candidates.remove(&key(row));
                }
            }
        }

        populated.extend(local.iter().chain(remote).map(|r| r.parent.clone()));
    }

    let mut renamed = HashMap::new();
    for row in local {
        if let Some(parent) = renamed.get(&row.parent) {
            row.parent.clone_from(parent);
        }

        if eligible(row)
            && !known.contains(&row.id)
            && let Some(id) = candidates.get_mut(&key(row)).and_then(VecDeque::pop_front)
            && (!populated.contains(&row.id) || !populated.contains(id))
        {
            renamed.insert(row.id.clone(), id.clone());
            row.id.clone_from(id);
        }
    }
}

fn children(rows: &[Row]) -> HashMap<&str, Vec<&str>> {
    let mut result = HashMap::<_, Vec<_>>::new();
    for row in rows {
        result
            .entry(row.parent.as_str())
            .or_default()
            .push(row.id.as_str());
    }

    result
}

pub fn merge(base: Option<&[Row]>, mut local: Vec<Row>, remote: &[Row]) -> Bookmarks {
    fn build(parent: &str, groups: &mut HashMap<String, Vec<Row>>, depth: usize) -> Vec<Item> {
        let mut items = Vec::new();
        for row in groups.remove(parent).unwrap_or_default() {
            if depth == MAX_DEPTH && row.kind == Kind::Folder {
                groups.entry(parent.to_owned()).or_default().push(row);
                continue;
            }

            items.push(match row.kind {
                Kind::Link => Item::Link(Bookmark {
                    id: row.id,
                    name: row.title,
                    url: row.url,
                    dates: row.dates,
                    ..Default::default()
                }),
                Kind::Folder => Item::Folder {
                    children: build(&row.id, groups, depth + 1),
                    id: row.id,
                    title: row.title,
                    dates: row.dates,
                },
                Kind::Separator => Item::Separator,
            });
        }

        items
    }

    match_additions(base, &mut local, remote);

    let base = base.unwrap_or_default();
    let before: HashMap<_, _> = base.iter().map(|r| (r.id.as_str(), r)).collect();
    let here: HashMap<_, _> = local.iter().map(|r| (r.id.as_str(), r)).collect();
    let mut merged: HashMap<_, _> = remote.iter().map(|r| (r.id.as_str(), r.clone())).collect();
    for row in base {
        if !here.contains_key(row.id.as_str()) && merged.get(row.id.as_str()) == Some(row) {
            merged.remove(row.id.as_str());
        }
    }
    for row in &local {
        if let Some(target) = merged.get_mut(row.id.as_str()) {
            target.dates = row.dates;
        }

        let Some(&old) = before.get(row.id.as_str()) else {
            merged.entry(&row.id).or_insert_with(|| row.clone());
            continue;
        };

        if row != old {
            let target = merged.entry(&row.id).or_insert_with(|| row.clone());
            if row.parent != old.parent {
                target.parent.clone_from(&row.parent);
            }
            if row.title != old.title {
                target.title.clone_from(&row.title);
            }
            if row.url != old.url {
                target.url.clone_from(&row.url);
            }
        }
    }

    // Prefer a local reorder. Otherwise keep remote order and append local additions.
    let old_order = children(base);
    let local_order = children(&local);
    let remote_order = children(remote);
    let mut groups = HashMap::<String, Vec<Row>>::new();
    for &parent in remote_order.keys().chain(local_order.keys()) {
        if groups.contains_key(parent) {
            continue;
        }

        let old = old_order.get(parent).map_or(&[][..], Vec::as_slice);
        let left = local_order.get(parent).map_or(&[][..], Vec::as_slice);
        let right = remote_order.get(parent).map_or(&[][..], Vec::as_slice);
        let reordered = left
            .iter()
            .filter(|id| before.get(**id).is_some_and(|r| r.parent == parent))
            .ne(old
                .iter()
                .filter(|id| here.get(**id).is_some_and(|r| r.parent == parent)));
        let (first, second) = if reordered {
            (left, right)
        } else {
            (right, left)
        };
        let items = groups.entry(parent.to_owned()).or_default();
        for &id in first.iter().chain(second) {
            if merged.get(id).is_some_and(|row| row.parent == parent) {
                items.push(merged.remove(id).unwrap());
            }
        }
    }

    let bar = build("bar", &mut groups, 0);
    let mut menu = build("menu", &mut groups, 0);
    // Concurrent moves can orphan a subtree or create a cycle.
    while let Some(parent) = groups.keys().next().cloned() {
        menu.extend(build(&parent, &mut groups, 0));
    }

    Bookmarks { bar, menu }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn v1_bookmarks_keep_dates_local_across_merges() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (mut store, _) = Store::<Bookmarks>::open(dir.path().join("bookmarks.json"), false);
        let dates = Dates::now();
        store.data.bar.push(Item::Link(Bookmark {
            id: "local".into(),
            name: "Example".into(),
            url: "https://example.org/".into(),
            dates,
            ..Default::default()
        }));

        let local = capture(&mut store)?;
        let mut data = serde_json::to_value(&local)?;
        assert_eq!(
            data,
            json!([{
                "id": "local", "parent": "bar", "kind": "link", "title": "Example",
                "url": "https://example.org/"
            }])
        );

        // The same bookmark was imported independently on another computer.
        data[0]["id"] = json!("remote");
        let remote: Vec<Row> = serde_json::from_value(data)?;
        store.data = merge(None, local, &remote);
        assert!(store.data.bar[0].dates() == dates);
        assert!(capture(&mut store)? == remote);
        assert!(
            merge(Some(&remote), capture(&mut store)?, &[])
                .bar
                .is_empty()
        );

        Ok(())
    }
}
