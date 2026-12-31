//! Hit test Ladybird's accessibility text without changing the page selection.
use std::collections::HashMap;

use anyhow::{Result, ensure};
use eframe::egui::{Vec2, vec2};
use unicode_segmentation::UnicodeSegmentation;

use super::{
    platform::{Attachment, Mapping},
    wire::Reader,
};

fn skip_details(r: &mut Reader) -> Result<()> {
    r.skip_text()?; // Description
    r.skip_text()?; // Value
    if r.u8()? != 0 {
        r.take(8)?; // Text control selection
    }

    r.take(8)?; // Text control origin
    for _ in 0..4 {
        r.skip_text()?; // URL, language, live and keybinding
    }

    r.take(32)?; // Table indices, sizes and caption ID
    r.skip_text()?;
    for _ in 0..2 {
        let count = r.u32()? as usize;
        r.take(count * 8)?; // Header IDs
    }
    for _ in 0..4 {
        if r.u8()? != 0 {
            r.take(8)?; // Numeric value, min, max and step
        }
    }

    Ok(())
}

fn coordinates<'a>(r: &mut Reader<'a>) -> Result<&'a [[u8; 4]]> {
    let count = r.u32()? as usize;

    Ok(r.take(count * 4)?.as_chunks::<4>().0)
}

fn character_at(data: &[[u8; 4]], ends: &[[u8; 4]], point: Vec2, width: f32) -> Option<usize> {
    let value = |n: &[u8; 4]| i32::from_le_bytes(*n);

    let lines = usize::try_from(value(data.first()?)).ok()?;
    let has_y = value(data.get(1)?) != 0;
    let (starts, data) = data[2..].split_at_checked(lines)?;
    let (tops, data) = data.split_at_checked(lines)?;
    let (heights, data) = data.split_at_checked(lines)?;
    let count = if has_y { data.len() / 2 } else { data.len() };
    let (xs, ys) = data.split_at(count);

    for line in 0..lines {
        let top = value(&tops[line]) as f32;
        let height = value(&heights[line]) as f32;
        if point.y < top || point.y >= top + height {
            continue;
        }

        let start = value(&starts[line]) as usize;
        let end = starts.get(line + 1).map_or(count, |n| value(n) as usize);
        let row = xs.get(start..end)?;
        for (i, x) in row.iter().enumerate() {
            let x = value(x) as f32;
            // Text leaves omit line ends. Bound the last glyph on a short wrapped line.
            let next = row
                .get(i + 1)
                .or_else(|| ends.get(line))
                .map_or(width.min(x + height), |n| value(n) as f32);
            let y = ys.get(start + i).map_or(top, |n| value(n) as f32);
            if (x.min(next)..x.max(next)).contains(&point.x) && (y..y + height).contains(&point.y) {
                return Some(start + i);
            }
        }
    }

    None
}

pub(super) fn word_at(
    mut r: Reader,
    handles: &[Attachment],
    point: Vec2,
) -> Result<Option<String>> {
    r.u64()?; // Tree sequence
    ensure!(
        r.u8()? != 0 && handles.len() == 1,
        "Missing accessibility tree"
    );
    let memory = Mapping::read(&handles[0], r.u64()? as usize)?;
    let mut r = Reader(memory.bytes());
    let mut origins = HashMap::new();

    // AccessibilityNodeData.cpp sends parents before their children, with relative bounds.
    for _ in 0..r.u32()? {
        let id = r.u64()?;
        let parent = r.u64()?;
        let children = r.u32()? as usize;
        r.take(children * 8)?;
        r.skip_utf16()?; // Role
        let len = r.u32()? as usize;
        let name = r.take(len)?;
        r.skip_utf16()?; // Display

        let offset = vec2(r.u32()? as i32 as f32, r.u32()? as i32 as f32);
        let size = vec2(r.u32()? as i32 as f32, r.u32()? as i32 as f32);
        let origin = origins.get(&parent).copied().unwrap_or(Vec2::ZERO) + offset;
        if children != 0 {
            origins.insert(id, origin);
        }

        r.take(14)?; // Focus, heading, selection and expansion flags
        let editable = r.u8()? != 0;
        r.u8()?; // Multiline
        let password = r.u8()? != 0;
        r.take(18)?; // Remaining flags, caret and selection
        if r.u8()? != 0 {
            skip_details(&mut r)?;
        }
        if r.u8()? != 0 {
            for _ in 0..7 {
                r.skip_text()?; // Text style
            }
        }
        if r.u8()? == 0 {
            continue;
        }

        let data = coordinates(&mut r)?;
        let ends = coordinates(&mut r)?;
        let local = point - origin;
        if editable
            || password
            || !(0.0..size.x).contains(&local.x)
            || !(0.0..size.y).contains(&local.y)
        {
            continue;
        }

        let Some(index) = character_at(data, ends, local, size.x) else {
            continue;
        };

        let text = std::str::from_utf8(name)?;
        let Some((byte, _)) = text.char_indices().nth(index) else {
            continue;
        };

        return Ok(text
            .unicode_word_indices()
            .find(|(start, word)| (*start..*start + word.len()).contains(&byte))
            .map(|(_, word)| word.to_owned()));
    }

    Ok(None)
}
