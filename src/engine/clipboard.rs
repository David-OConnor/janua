use arboard::Clipboard;

use super::{
    Engine,
    messages::{client, server},
    wire::{CLIENT, MAX_INLINE, SERVER, Wire, header},
};

#[derive(Clone, Copy, PartialEq)]
#[repr(u8)]
pub enum PasteMode {
    Formatted = 0,
    PlainText = 1,
}

pub(super) struct Paste {
    view: u64,
    item: Vec<u8>,
    before: Option<u64>,
    after: u64,
    read: Option<u64>,
}

fn clipboard_item(mode: PasteMode) -> Option<Vec<u8>> {
    let mut clipboard = Clipboard::new().ok()?;
    let mut item = vec![0; 4]; // Representation count

    let mut add = |mime: &str, text: String| {
        // Leave room for the message header, both lengths and the variant tag.
        if 16 + item.len() + 9 + mime.len() + text.len() <= MAX_INLINE {
            item[0] += 1;
            item.put(mime);
            item.put(0u8); // ByteString
            item.put(text.as_str());
        }
    };

    if let Ok(text) = clipboard.get_text() {
        add("text/plain", text.replace("\r\n", "\n"));
    }
    if mode == PasteMode::Formatted
        && let Ok(html) = clipboard.get().html()
    {
        add("text/html", html);
    }

    (item[0] != 0).then_some(item)
}

impl Engine {
    // Hub clipboard reads carry no view ID. Bracket the synchronous paste handler with
    // ordered replies and accept only a single read between them.
    pub fn paste(&mut self, view: u64, mode: PasteMode) {
        let Some(item) = clipboard_item(mode) else {
            return;
        };

        let before = self.request_id();
        let after = self.request_id();
        self.pastes.push_back(Paste {
            view,
            item,
            before: Some(before),
            after,
            read: None,
        });

        let boundary = |request| {
            let mut message = header(SERVER, server::VIEW_DESCRIPTION, request);
            message.put(view);
            self.send(message);
        };

        boundary(before);
        self.view(server::PASTE, view, |b| b.put(mode as u8));
        boundary(after);
    }

    fn reply_clipboard(&self, request: u64, item: &[u8]) {
        let mut reply = header(CLIENT, client::APP_READ_CLIPBOARD_ITEM + 1, request);
        reply.extend_from_slice(item);
        self.send(reply);
    }

    pub(super) fn clipboard_request(&mut self, request: u64) {
        if let Some(paste) = self.pastes.front_mut()
            && paste.before.is_none()
        {
            let Some(previous) = paste.read.replace(request) else {
                return;
            };

            self.pastes.pop_front();
            self.reply_clipboard(previous, &[0; 4]);
        }

        self.reply_clipboard(request, &[0; 4]);
    }

    pub(super) fn paste_boundary(&mut self, request: u64) {
        let Some(paste) = self.pastes.front_mut() else {
            return;
        };

        if paste.before == Some(request) {
            paste.before = None;
        } else if paste.after == request {
            let paste = self.pastes.pop_front().unwrap();
            if let Some(read) = paste.read {
                let item = if self.surfaces.contains_key(&paste.view) {
                    paste.item.as_slice()
                } else {
                    &[0; 4]
                };

                self.reply_clipboard(read, item);
            }
        }
    }
}
