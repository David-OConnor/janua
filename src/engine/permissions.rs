use anyhow::{Result, bail, ensure};

use super::{
    Engine,
    messages::{client, server},
    wire::{CLIENT, Reader, Wire, header},
};

// Web::Permissions::PermissionName
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Device {
    Camera = 0,
    Microphone = 2,
}

// The first three PromptOutcome values also encode WebView::PermissionDecision.
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Outcome {
    AllowAlways = 0,
    AllowOnce = 1,
    Block = 2,
    Dismissed = 3,
    Cancelled = 5,
}

#[derive(Default)]
pub struct Access {
    pub in_use: bool,
    pub decision: Option<Outcome>,
}

#[derive(Default)]
pub struct Site {
    pub origin: Option<String>,
    pub camera: Access,
    pub microphone: Access,
    encoded_origin: Vec<u8>,
}

impl Site {
    pub(super) fn read(r: &mut Reader) -> Result<Self> {
        let mut site = Self::default();
        let count = r.u32()?;
        let indicators = r.take(count as usize)?;
        site.microphone.in_use = indicators.contains(&2);
        site.camera.in_use = indicators.contains(&3);

        // Janua doesn't offer display capture.
        if r.u32()? != 0 {
            return Ok(site);
        }

        r.take(4)?; // Background color
        if r.u8()? != 0 {
            let start = r.0;
            site.origin = r.origin()?;
            site.encoded_origin = start[..start.len() - r.0.len()].to_vec();
        }

        for _ in 0..r.u32()? {
            let name = r.u8()?;
            let decision = if r.u8()? == 0 {
                None
            } else {
                match r.u8()? {
                    0 => Some(Outcome::AllowAlways),
                    1 => Some(Outcome::AllowOnce),
                    2 => Some(Outcome::Block),
                    _ => bail!("Invalid permission decision"),
                }
            };
            r.take(2)?; // Live one-time grant, requested by page
            match name {
                0 => site.camera.decision = decision,
                2 => site.microphone.decision = decision,
                _ => {}
            }
        }

        Ok(site)
    }
}

pub struct Choice {
    pub label: String,
    id: Vec<u8>,
}

pub struct Prompt {
    pub request: u64,
    pub view: u64,
    pub device: Device,
    pub origin: Option<String>,
    pub os_hint: bool,
    pub system_denied: bool,
    pub choices: Vec<Choice>,
    pub selected: usize,
    pub shown: bool,
    payload: Vec<u8>,
}

impl Prompt {
    pub(super) fn read(request: u64, mut r: Reader) -> Result<Self> {
        let view = r.u64()?;
        let payload = r.0;
        let device = match r.u8()? {
            0 => Device::Camera,
            2 => Device::Microphone,
            _ => bail!("Unsupported permission"),
        };
        let origin = r.origin()?;
        let is_file = r.u8()? != 0;
        ensure!(is_file == origin.is_none(), "Invalid permission origin");
        let os_hint = r.u8()? != 0;
        let system_denied = match r.u8()? {
            0 => false,
            1 => true,
            _ => bail!("Invalid permission prompt"),
        };

        let mut choices = Vec::new();
        let mut selected = 0;
        for _ in 0..r.u32()? {
            let len = r.u32()?;
            let id = r.take(len as usize)?.to_vec();
            let label = r.text()?;
            if r.u8()? != 0 {
                selected = choices.len();
            }
            choices.push(Choice { id, label });
        }
        ensure!(r.0.is_empty(), "Invalid permission request");

        Ok(Self {
            request,
            view,
            device,
            origin,
            os_hint,
            system_denied,
            choices,
            selected,
            shown: false,
            payload: payload.to_vec(),
        })
    }
}

impl Engine {
    pub fn reset_permission(&self, view: u64, site: &Site, device: Device) {
        if site.origin.is_none() {
            return;
        }

        self.view(server::SET_SITE_PERMISSION, view, |b| {
            b.extend_from_slice(&site.encoded_origin);
            b.put(device as u8);
            b.put(false); // Clear the decision and any temporary block.
        });
    }

    pub fn permission_shown(&self, prompt: &mut Prompt) {
        prompt.shown = true;
        self.view(server::DID_SHOW_PERMISSION_PROMPT, prompt.view, |b| {
            b.extend_from_slice(&prompt.payload);
        });
    }

    pub fn answer_permission(&self, prompt: &Prompt, outcome: Outcome) {
        if prompt.system_denied {
            self.permission_reply(prompt.request, Outcome::Dismissed);

            return;
        }

        if matches!(outcome, Outcome::AllowAlways | Outcome::AllowOnce)
            && let Some(choice) = prompt.choices.get(prompt.selected)
        {
            self.view(
                server::DID_CHOOSE_PERMISSION_PROMPT_DEVICE,
                prompt.view,
                |b| {
                    b.extend_from_slice(&prompt.payload);
                    b.put(choice.id.len() as u32);
                    b.extend_from_slice(&choice.id);
                },
            );
        }

        self.permission_reply(prompt.request, outcome);
    }

    pub fn cancel_permission(&self, request: u64) {
        self.permission_reply(request, Outcome::Cancelled);
    }

    fn permission_reply(&self, request: u64, outcome: Outcome) {
        let mut reply = header(CLIENT, client::REQUEST_PERMISSION + 1, request);
        reply.put(outcome as u8);
        self.send(reply);
    }
}
