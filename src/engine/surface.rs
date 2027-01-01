use std::collections::HashMap;

use anyhow::{Result, ensure};
use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions};

#[cfg(target_os = "macos")]
use super::platform::BackingStore;
use super::{
    platform::{Attachment, Mapping},
    wire::Reader,
};

#[cfg(not(target_os = "macos"))]
type BackingStore = Bitmap;

struct Bitmap {
    memory: Mapping,
    size: [usize; 2],
    bgra: bool,
}

impl Bitmap {
    fn read(r: &mut Reader, handle: &Attachment, max_side: usize) -> Result<Self> {
        ensure!(r.u8()? == 1, "Ladybird did not provide a CPU bitmap");
        let size = [r.u32()? as usize, r.u32()? as usize];
        ensure!(
            size.iter().all(|s| (1..=max_side).contains(s)),
            "Invalid bitmap dimensions"
        );

        let format = r.u32()?;
        ensure!((1..=4).contains(&format), "Unsupported bitmap format");
        let _alpha = r.u32()?;
        let memory = Mapping::read(handle, size[0] * size[1] * 4)?;

        Ok(Self {
            memory,
            size,
            bgra: format <= 2,
        })
    }

    #[cfg(not(target_os = "macos"))]
    fn copy(&self, rect: [usize; 4]) -> Option<ColorImage> {
        Some(copy_pixels(
            self.memory.bytes(),
            self.size[0] * 4,
            self.bgra,
            rect,
        ))
    }
}

pub(super) fn copy_pixels(
    bytes: &[u8],
    stride: usize,
    bgra: bool,
    [x, y, w, h]: [usize; 4],
) -> ColorImage {
    let mut pixels = Vec::with_capacity(w * h);
    for row in y..y + h {
        let start = row * stride + x * 4;
        let line = bytes[start..start + w * 4].as_chunks::<4>().0.iter();
        if bgra {
            pixels.extend(line.map(|p| Color32::from_rgb(p[2], p[1], p[0])));
        } else {
            pixels.extend(line.map(|p| Color32::from_rgb(p[0], p[1], p[2])));
        }
    }

    ColorImage::new([w, h], pixels)
}

pub fn favicon(r: &mut Reader, handles: &[Attachment]) -> Result<Option<ColorImage>> {
    if r.u8()? == 0 {
        return Ok(None);
    }

    ensure!(!handles.is_empty(), "Missing favicon bitmap");
    let bitmap = Bitmap::read(r, &handles[0], 512)?;
    let [w, h] = bitmap.size;
    let pixels = bitmap
        .memory
        .bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, a]| {
            let (r, b) = if bitmap.bgra { (b, r) } else { (r, b) };

            Color32::from_rgba_premultiplied(r, g, b, a)
        })
        .collect();

    Ok(Some(ColorImage::new([w, h], pixels)))
}

#[derive(Default)]
pub struct Surface {
    pub zoom: Option<f32>,
    pub editing: bool,
    pub pending_word: Option<(u64, egui::Vec2)>,
    buffers: HashMap<u32, BackingStore>,
    front: Option<u32>,
    size: [usize; 2],
    damage: Option<[usize; 4]>,
    texture: Option<TextureHandle>,
}

impl Surface {
    pub fn install(&mut self, r: &mut Reader, handles: &[Attachment], replace: bool) -> Result<()> {
        let count = r.u32()? as usize;
        ensure!(
            count > 0 && count == handles.len(),
            "Missing bitmap attachments"
        );
        let ids = r.take(count * 4)?;
        ensure!(r.u32()? as usize == count, "Bitmap count mismatch");

        if replace {
            self.clear();
        }
        for (index, handle) in handles.iter().enumerate() {
            let id = u32::from_le_bytes(ids[index * 4..index * 4 + 4].try_into()?);
            if replace && index == 0 {
                self.front = Some(id);
            }

            #[cfg(target_os = "macos")]
            let bitmap = BackingStore::new(handle)?;
            #[cfg(not(target_os = "macos"))]
            let bitmap = {
                ensure!(r.u8()? == 0, "Unsupported shared GPU handle");

                Bitmap::read(r, handle, 32768)?
            };
            self.buffers.insert(id, bitmap);
        }

        Ok(())
    }

    pub fn retire(&mut self, r: &mut Reader) -> Result<()> {
        for _ in 0..r.u32()? {
            let id = r.u32()?;
            self.buffers.remove(&id);
            if self.front == Some(id) {
                self.front = None;
                self.size = [0, 0];
            }
        }

        Ok(())
    }

    pub fn clear(&mut self) {
        self.buffers.clear();
        self.front = None;
        self.size = [0, 0];
        self.damage = None;
    }

    // Return the previous front to the compositor. It may immediately overwrite it.
    pub fn present(&mut self, id: u32, size: [usize; 2]) -> u32 {
        let Some(bitmap) = self.buffers.get(&id) else {
            return id;
        };

        if size[0] > bitmap.size[0] || size[1] > bitmap.size[1] {
            return id;
        }

        self.size = size;

        // Ladybird uses -1 when a hidden tab's previous front has been retired.
        self.front.replace(id).unwrap_or(u32::MAX)
    }

    pub fn accept(&mut self, id: u32, rect: [usize; 4]) {
        if self.front != Some(id) {
            return;
        }

        // If several presentations arrive before paint, the last damage alone is insufficient.
        self.damage = Some(if self.damage.is_none() {
            rect
        } else {
            [0, 0, self.size[0], self.size[1]]
        });
    }

    pub fn hide(&mut self) {
        self.texture = None;
    }

    pub fn texture(&mut self, ctx: &egui::Context) -> Option<&TextureHandle> {
        let [w, h] = self.size;
        if w == 0 || h == 0 {
            return self.texture.as_ref();
        }

        let bitmap = self.buffers.get(&self.front?)?;
        if self
            .texture
            .as_ref()
            .is_none_or(|t| t.resolution() != self.size)
        {
            self.texture =
                Some(ctx.load_texture("page", bitmap.copy([0, 0, w, h])?, TextureOptions::NEAREST));
            self.damage = None;
        } else if let Some([x, y, dw, dh]) = self.damage {
            let region = if dw > 0 && dh > 0 && x + dw <= w && y + dh <= h {
                [x, y, dw, dh]
            } else {
                [0, 0, w, h]
            };

            self.texture.as_mut()?.set_partial(
                [region[0], region[1]],
                bitmap.copy(region)?,
                TextureOptions::NEAREST,
            );
            self.damage = None;
        }

        self.texture.as_ref()
    }
}
