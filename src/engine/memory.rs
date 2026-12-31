use std::collections::HashMap;

use anyhow::Result;

use super::{
    Engine, Event,
    messages::server,
    wire::{MAX_INLINE, Reader, SERVER, Wire, header},
};

// Leave room for the restore message header and view ID.
const MAX_HISTORY: usize = MAX_INLINE - 24;

pub struct Discarded {
    state: u64,
    history: Vec<u8>,
}

enum Pending {
    Check { view: u64 },
    Snapshot { view: u64, generation: u64 },
    Keep { view: u64, history: Vec<u8> },
    Restore { view: u64 },
}

#[derive(Default)]
pub(super) struct Memory {
    unloading: bool,
    // Whether to restore the Hub's pin if the view stays open.
    manual: HashMap<u64, bool>,
    pending: HashMap<u64, Pending>,
}

impl Engine {
    pub(super) fn set_unloading(&mut self, unloading: bool) {
        if unloading != self.memory.unloading {
            self.memory.unloading = unloading;
            for &view in self.surfaces.keys() {
                self.report_history(view);
            }
        }
    }

    pub(super) fn report_history(&self, view: u64) {
        self.view(server::SET_REPORTS_SESSION_HISTORY, view, |b| {
            b.put(self.reports_history(view))
        });
    }

    fn reports_history(&self, view: u64) -> bool {
        self.memory.unloading || self.memory.manual.contains_key(&view)
    }

    pub fn can_unload(&self, view: u64, url: &str, pinned: bool) -> bool {
        self.memory.manual.contains_key(&view)
            || self.memory.unloading && !pinned && !url.starts_with("file:")
    }

    pub fn check_unload(&mut self, view: u64, pinned: bool) {
        if self.memory.manual.contains_key(&view) {
            return;
        }

        // The Hub rejects pinned views even for manual unloads.
        if pinned {
            self.pin(view, false);
        }

        self.memory.manual.insert(view, pinned);
        self.report_history(view);
        self.request(
            server::UNLOAD_BY_USER_CHECK,
            view,
            Pending::Check { view },
            |_| {},
        );
    }

    pub fn unload(&self, view: u64) {
        self.view(server::UNLOAD_BY_USER, view, |_| {});
    }

    pub fn end_unload(&mut self, view: u64) {
        let Some(pinned) = self.memory.manual.remove(&view) else {
            return;
        };

        if !self.surfaces.contains_key(&view) {
            return;
        }

        if pinned {
            self.pin(view, true);
        }
        if !self.memory.unloading {
            self.report_history(view);
        }
    }

    pub fn toggle_mute(&self, view: u64) {
        self.view(server::TOGGLE_PAGE_MUTE_STATE, view, |_| {});
    }

    pub fn pin(&mut self, view: u64, pinned: bool) {
        if let Some(restore_pin) = self.memory.manual.get_mut(&view) {
            *restore_pin = pinned;
            return;
        }

        self.view(server::SET_PINNED, view, |b| b.put(pinned));
    }

    pub fn decline_discard(&mut self, view: u64, generation: u64) {
        self.view(server::DECLINE_DISCARD, view, |b| b.put(generation));
        self.end_unload(view);
    }

    fn request(&mut self, id: u32, view: u64, pending: Pending, args: impl FnOnce(&mut Vec<u8>)) {
        let request = self.request_id();
        let mut data = header(SERVER, id, request);
        data.put(view);
        args(&mut data);
        self.memory.pending.insert(request, pending);
        self.send(data);
    }

    pub fn discard(&mut self, view: u64, generation: u64) {
        self.request(
            server::SESSION_HISTORY_SNAPSHOT,
            view,
            Pending::Snapshot { view, generation },
            |_| {},
        );
    }

    pub fn forget(&self, discarded: Discarded) {
        self.view(server::FORGET_DISCARDED_STATE, discarded.state, |_| {});
    }

    pub fn restore(&mut self, view: u64, discarded: Discarded) {
        self.view(server::RESTORE_DISCARDED_STATE, view, |b| {
            b.put(discarded.state)
        });

        self.request(
            server::RESTORE_SESSION_HISTORY,
            view,
            Pending::Restore { view },
            |b| {
                b.extend(discarded.history);
            },
        );
    }

    pub(super) fn memory_reply(
        &mut self,
        id: u32,
        request: u64,
        mut r: Reader<'_>,
        has_handles: bool,
    ) -> Result<Option<Event>> {
        let Some(pending) = self.memory.pending.remove(&request) else {
            return Ok(None);
        };

        match (id, pending) {
            (server::UNLOAD_BY_USER_CHECK_REPLY, Pending::Check { view }) => {
                if !self.surfaces.contains_key(&view) {
                    return Ok(None);
                }

                // The Hub can unload a whole group. Only the selected tab was requested.
                if r.u8()? != 0 && r.u32()? == 0 {
                    return Ok(Some(Event::UnloadReady(view)));
                }

                self.end_unload(view);

                return Ok(Some(Event::Notice(
                    "This tab can’t be unloaded on its own right now.".into(),
                )));
            }
            (server::SESSION_HISTORY_SNAPSHOT_REPLY, Pending::Snapshot { view, generation }) => {
                if !self.surfaces.contains_key(&view) {
                    return Ok(None);
                }

                // Only unload if the history can be replayed as one inline message.
                if !self.reports_history(view)
                    || has_handles
                    || r.u8()? == 0
                    || r.0.is_empty()
                    || r.0.len() > MAX_HISTORY
                {
                    let manual = self.memory.manual.contains_key(&view);
                    self.decline_discard(view, generation);

                    return Ok(manual.then(|| {
                        Event::Notice("Could not save this tab’s history for unloading.".into())
                    }));
                }

                let history = r.0.to_vec();
                self.request(
                    server::KEEP_STATE_FOR_DISCARDING,
                    view,
                    Pending::Keep { view, history },
                    |b| {
                        b.put(generation);
                    },
                );
            }
            (server::KEEP_STATE_FOR_DISCARDING_REPLY, Pending::Keep { view, history }) => {
                // The Hub rechecks eligibility before granting the discard.
                if r.u8()? != 0 {
                    let state = r.u64()?;

                    return Ok(Some(Event::Discarded(view, Discarded { state, history })));
                }

                let manual = self.memory.manual.contains_key(&view);
                self.end_unload(view);
                if manual {
                    return Ok(Some(Event::Notice(
                        "This tab can’t be unloaded right now.".into(),
                    )));
                }
            }
            (server::RESTORE_SESSION_HISTORY_REPLY, Pending::Restore { view }) => {
                if r.u8()? == 0 {
                    return Ok(Some(Event::RestoreFailed(view)));
                }
            }
            _ => {}
        }

        Ok(None)
    }
}
