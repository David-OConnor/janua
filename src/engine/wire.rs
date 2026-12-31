//! Ladybird 2026.53.0, Services/Hub/{HubServer,HubClient}.ipc.
use anyhow::{Result, bail, ensure};

use super::{messages::server, platform::Attachment};

pub const SERVER: u32 = 622382276;
pub const CLIENT: u32 = 1702371772;
pub const MAX_INLINE: usize = if cfg!(windows) { 1024 * 1024 } else { 65536 };

pub struct Packet {
    pub bytes: Vec<u8>,
    pub handles: Vec<Attachment>,
}

pub trait Value {
    fn write(self, out: &mut Vec<u8>);
}

macro_rules! numbers {
    ($($t:ty),*) => {$(
        impl Value for $t {
            fn write(self, out: &mut Vec<u8>) {
                out.extend(self.to_le_bytes());
            }
        }
    )*};
}

numbers!(u8, u32, i32, u64, f64);

impl Value for bool {
    fn write(self, out: &mut Vec<u8>) {
        out.push(self as u8);
    }
}

impl Value for &str {
    fn write(self, out: &mut Vec<u8>) {
        out.put(self.len() as u32);
        out.extend(self.as_bytes());
    }
}

pub trait Wire {
    fn put(&mut self, value: impl Value);
}

impl Wire for Vec<u8> {
    fn put(&mut self, value: impl Value) {
        value.write(self);
    }
}

pub fn header(endpoint: u32, id: u32, request: u64) -> Vec<u8> {
    let mut data = Vec::with_capacity(64);
    data.put(endpoint);
    data.put(id);
    data.put(request);

    data
}

pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        ensure!(count <= self.0.len(), "Short Ladybird message");

        let (bytes, rest) = self.0.split_at(count);
        self.0 = rest;

        Ok(bytes)
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    pub fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into()?))
    }

    pub fn skip_text(&mut self) -> Result<()> {
        let len = self.u32()? as usize;
        self.take(len)?;

        Ok(())
    }

    pub fn skip_utf16(&mut self) -> Result<()> {
        let latin = self.u8()? != 0;
        let units = self.u32()? as usize;
        self.take(units * if latin { 1 } else { 2 })?;

        Ok(())
    }

    pub fn skip_url(&mut self) -> Result<()> {
        self.skip_text()?;

        self.skip_blob_entry()
    }

    pub fn url(&mut self) -> Result<String> {
        let url = self.text()?;
        self.skip_blob_entry()?;

        Ok(url)
    }

    fn skip_blob_entry(&mut self) -> Result<()> {
        if self.u8()? == 0 {
            return Ok(());
        }

        // A blob URL also carries a token and origin.
        if self.u8()? != 0 {
            self.u64()?;
        }
        self.origin()?;

        Ok(())
    }

    pub fn origin(&mut self) -> Result<Option<String>> {
        fn host(r: &mut Reader) -> Result<String> {
            use std::net::{Ipv4Addr, Ipv6Addr};

            match r.u8()? {
                0 => Ok(Ipv4Addr::from(r.u32()?).to_string()),
                1 => {
                    ensure!(r.u32()? == 16, "Invalid IPv6 address");
                    let bytes: [u8; 16] = r.take(16)?.try_into()?;

                    Ok(format!("[{}]", Ipv6Addr::from(bytes)))
                }
                2 | 3 => r.text(),
                _ => bail!("Invalid URL host"),
            }
        }

        let opaque = self.u8()? != 0;
        if opaque {
            self.skip_text()?; // Opaque origin nonce
            self.u8()?; // Origin type
            if self.u8()? == 0 {
                return Ok(None);
            }
        }

        let scheme = if self.u8()? != 0 {
            self.text()?
        } else {
            String::new()
        };
        let mut authority = host(self)?;
        if self.u8()? != 0 {
            let port = u16::from_le_bytes(self.take(2)?.try_into()?);
            authority.push_str(&format!(":{port}"));
        }
        if self.u8()? != 0 {
            host(self)?; // Domain
        }

        Ok((!opaque).then(|| format!("{scheme}://{authority}")))
    }

    pub fn text(&mut self) -> Result<String> {
        let len = self.u32()? as usize;

        Ok(String::from_utf8_lossy(self.take(len)?).into_owned())
    }

    pub fn utf16(&mut self) -> Result<String> {
        let latin = self.u8()? != 0;
        let len = self.u32()? as usize;
        if latin {
            return Ok(self.take(len)?.iter().copied().map(char::from).collect());
        }

        let chars = self
            .take(len * 2)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes([b[0], b[1]]));

        Ok(char::decode_utf16(chars)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect())
    }
}

pub fn put_utf16(data: &mut Vec<u8>, text: &str) {
    data.put(false);
    data.put(text.encode_utf16().count() as u32);
    for unit in text.encode_utf16() {
        data.extend(unit.to_le_bytes());
    }
}

pub fn ui_info(dark: bool) -> Vec<u8> {
    let mut info = vec![0; 6]; // No reserved shortcuts or font overrides
    info.put(if dark { 1u32 } else { 2 }); // Web::CSS::PreferredColorScheme
    info.extend([0; 20]); // Optional OS services and presentation preferences
    info.put(1u32);
    info.put("en-US");
    info.extend([0; 6]); // No platform GPU handles

    info
}

pub fn theme(dark: bool) -> Vec<u8> {
    // LibGfx/SystemTheme.h: BGRA colors by ColorRole, followed by flags and alignment.
    let colors: [u32; 27] = if dark {
        [
            0, 0x4d4d5f, 0x424242, 0xffffff, 0, 0x0000ff, 0x555555, 0xffffff, 0x202428, 0xffffff,
            0x00ffff, 0x008000, 0x505050, 0x606060, 0x3daee9, 0x14141a, 0x8888cc, 0xff00ff,
            0xd5d0c7, 0xff0000, 0x14141a, 0x3d3e40, 0x444444, 0xffffff, 0xffffff, 0x323232,
            0xffff00,
        ]
    } else {
        [
            0, 0x006d73, 0xffffff, 0x202428, 0, 0x0000ff, 0xf2f3f5, 0x15191d, 0xffffff, 0,
            0x00ffff, 0x008000, 0xe5e7eb, 0xd0d3d9, 0x97d9ec, 0x28759c, 0x0000ee, 0xff00ff,
            0x74777b, 0xff0000, 0x86c9e5, 0x808080, 0xffffe1, 0, 0xffffff, 0xf5f6f8, 0xffff00,
        ]
    };
    let mut bytes = Vec::new();
    for color in colors {
        bytes.put(color | 0xff000000);
    }
    bytes.extend([0, dark as u8, 0, 0]); // NoRole, IsDark, padding

    bytes
}

pub fn create(request: u64, scale: f64, theme_len: usize, private: bool, dark: bool) -> Vec<u8> {
    let mut data = header(SERVER, server::CREATE_VIEW, request);
    data.put(private);
    data.put(scale);
    data.put(60.0);
    data.extend([0, 0, 1]); // No display or HDR override, theme attached
    data.put(theme_len as u64);
    data.extend([0, 0, 0, dark as u8, 1]); // No screen override, owner or remote layer. Tab.

    data
}
