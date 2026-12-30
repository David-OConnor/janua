use std::collections::HashMap;

use anyhow::Result;

use super::{
    Engine, Event,
    messages::server,
    wire::{Reader, SERVER, Wire, header},
};

// Leave room for the restore message header and view ID.
const MAX_HISTORY: usize = if cfg!(windows) { 1024 * 1024 } else { 65536 } - 24;

pub struct Discarded {
    state: u64,
    history: Vec<u8>,
}

enum Pending {
    Snapshot { view: u64, generation: u64 },
    Keep { view: u64, history: Vec<u8> },
    Restore { view: u64 },
}

#[derive(Default)]
pub(super) struct Memory {
    unloading: bool,
    request: u64,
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
            b.put(self.memory.unloading)
        });
    }

    pub fn pin(&self, view: u64, pinned: bool) {
        self.view(server::SET_PINNED, view, |b| b.put(pinned));
    }

    pub fn decline_discard(&self, view: u64, generation: u64) {
        self.view(server::DECLINE_DISCARD, view, |b| b.put(generation));
    }

    fn request(&mut self, id: u32, view: u64, pending: Pending, args: impl FnOnce(&mut Vec<u8>)) {
        // CREATE_VIEW uses tab IDs from the low end.
        self.memory.request += 1;
        let request = u64::MAX - self.memory.request;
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
            (server::SESSION_HISTORY_SNAPSHOT_REPLY, Pending::Snapshot { view, generation }) => {
                if !self.surfaces.contains_key(&view) {
                    return Ok(None);
                }

                // Only unload if the history can be replayed as one inline message.
                if !self.memory.unloading
                    || has_handles
                    || r.u8()? == 0
                    || r.0.is_empty()
                    || r.0.len() > MAX_HISTORY
                {
                    self.decline_discard(view, generation);

                    return Ok(None);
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
