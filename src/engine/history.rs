use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{
    Engine, Event,
    messages::{client, server},
    wire::{MAX_INLINE, Reader, SERVER, Wire, header},
};
use crate::history::Entry;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryQuery {
    request_id: u64,
    pub query: String,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Deserialize)]
struct Removal {
    url: String,
}

impl Engine {
    pub(super) fn history_event(&mut self, id: u32, mut r: Reader) -> Result<Option<Event>> {
        let page = r.u64()?;
        match id {
            client::WEB_UI_OPENED => {
                if r.text()? == "history" && (r.u8()? != 0) == self.private {
                    self.history_pages.insert(page);
                }

                return Ok(None);
            }
            client::WEB_UI_CLOSED => {
                self.history_pages.remove(&page);

                return Ok(None);
            }
            client::WEB_UI_MESSAGE if self.history_pages.contains(&page) => {}
            _ => return Ok(None),
        }

        let name = r.text()?;
        let data = r.text()?;
        match name.as_str() {
            "loadHistoryEntries" => {
                let Ok(mut query) = serde_json::from_str::<HistoryQuery>(&data) else {
                    return Ok(None);
                };

                query.limit = query.limit.clamp(1, 50);
                if !self.private && query.query.len() <= 16_384 {
                    return Ok(Some(Event::LoadHistory(page, query)));
                }

                // Even an empty result echoes the search term.
                query.query.truncate(query.query.floor_char_boundary(1024));
                self.send_history(page, &query, &[]);
            }
            "removeHistoryEntry" | "forgetHistorySite" if !self.private => {
                if let Ok(Removal { url }) = serde_json::from_str(&data) {
                    return Ok(Some(Event::RemoveHistory {
                        url,
                        site: name == "forgetHistorySite",
                    }));
                }
            }
            _ => {}
        }

        Ok(None)
    }

    pub fn send_history(&self, page: u64, query: &HistoryQuery, entries: &[Entry]) {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Results<'a> {
            #[serde(flatten)]
            query: &'a HistoryQuery,
            entries: &'a [Entry],
            has_more: bool,
        }

        // The page resumes at the number of rows received. Keep replies inline.
        let mut count = entries.len().min(query.limit as usize);
        loop {
            let data = serde_json::to_string(&Results {
                query,
                entries: &entries[..count],
                has_more: count > 0 && count < entries.len(),
            })
            .unwrap();
            let mut reply = header(SERVER, server::SEND_WEB_UI_MESSAGE, 0);
            reply.put(page);
            reply.put("loadHistoryEntries");
            reply.put(data.as_str());
            if reply.len() <= MAX_INLINE {
                self.send(reply);
                return;
            }

            if count == 0 {
                return;
            }

            count /= 2;
        }
    }
}
