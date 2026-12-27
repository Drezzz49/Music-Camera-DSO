//! The game's own interface font, `chat_unicode`: an atlas of glyphs with their
//! outlines drawn in, and a table of where each one is. Like the other art it is
//! read from the client on this PC; without it text is drawn with Windows' fonts.
//!
//! Everything read here is treated as untrusted: bad data gives `None`.

use std::collections::HashMap;
use std::sync::OnceLock;

/// The atlas and the table, as the client names them.
pub const ATLAS: &str = "chat_unicode0.dds";
pub const TABLE: &str = "chat_unicode0_info.bytes";

/// The font once it has been found.
pub static GAME: OnceLock<GameFont> = OnceLock::new();

/// Asked for at this size, the glyphs are drawn as large as in the atlas.
const SIZE: f32 = 20.0;
/// From the top of one line to the next, in atlas pixels.
const LINE: f32 = 23.0;

#[derive(Clone, Copy)]
struct Glyph {
    width: usize,
    height: usize,
    x: usize,
    y: usize,
    /// Where the picture goes from the pen, and how far the pen moves.
    left: f32,
    top: f32,
    advance: f32,
}

pub struct GameFont {
    glyphs: HashMap<u32, Glyph>,
    /// Pairs that sit closer or further apart than usual.
    kerning: HashMap<(u32, u32), f32>,
    atlas: Vec<u8>,
    width: usize,
    height: usize,
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(data.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

/// Sixteenths of a pixel.
fn fine(value: u16) -> f32 {
    f32::from(value as i16) / 16.0
}

impl GameFont {
    /// The table is a header of 32 bytes, 16 bytes for each glyph and then 6
    /// for each kerning pair. The atlas is an 8-bit `.dds`.
    pub fn read(table: &[u8], atlas: &[u8]) -> Option<Self> {
        if u32_at(table, 0)? != 0x0001_1337 || !atlas.starts_with(b"DDS ") || u32_at(atlas, 88)? != 8 {
            return None;
        }
        let (height, width) = (u32_at(atlas, 12)?, u32_at(atlas, 16)?);
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return None;
        }
        let pixels = atlas.get(128..128 + width * height)?.to_vec();
        let pairs = u32_at(table, 24)?;
        let count = table.len().checked_sub(32)?.checked_sub(pairs.checked_mul(6)?)? / 16;
        let mut glyphs = HashMap::new();
        for i in 0..count {
            let field = |n: usize| u16_at(table, 32 + i * 16 + n * 2);
            let glyph = Glyph {
                width: field(1)?.into(),
                height: field(2)?.into(),
                x: field(3)?.into(),
                y: field(4)?.into(),
                left: fine(field(5)?),
                top: fine(field(6)?),
                advance: fine(field(7)?),
            };
            if glyph.x + glyph.width <= width && glyph.y + glyph.height <= height {
                glyphs.insert(u32::from(field(0)?), glyph);
            }
        }
        let kerning = (0..pairs)
            .map(|i| {
                let at = 32 + count * 16 + i * 6;
                let pair = (u16_at(table, at)?.into(), u16_at(table, at + 2)?.into());
                Some((pair, fine(u16_at(table, at + 4)?)))
            })
            .collect::<Option<_>>()?;
        (!glyphs.is_empty()).then_some(Self {
            glyphs,
            kerning,
            atlas: pixels,
            width,
            height,
        })
    }

    /// Whether every character of `text` is in the font.
    pub fn covers(&self, text: &str) -> bool {
        text.chars().all(|c| self.glyphs.contains_key(&u32::from(c)))
    }

    /// Each glyph of `text` with where its pen is, in atlas pixels, and where
    /// the pen ends up.
    fn laid<'a>(&'a self, text: &'a str) -> impl Iterator<Item = (Glyph, f32, f32)> + 'a {
        let mut pen = 0.0;
        let mut before = None;
        text.chars().filter_map(move |c| {
            let code = u32::from(c);
            let glyph = *self.glyphs.get(&code)?;
            pen += before
                .and_then(|b| self.kerning.get(&(b, code)))
                .copied()
                .unwrap_or(0.0);
            before = Some(code);
            let at = pen;
            pen += glyph.advance;
            Some((glyph, at, pen))
        })
    }

    /// Width and height of `text` at `size` pixels.
    pub fn measure(&self, text: &str, size: f32) -> (i32, i32) {
        let scale = size / SIZE;
        let end = self.laid(text).last().map_or(0.0, |(.., end)| end);
        ((end * scale).ceil() as i32, (LINE * scale).ceil() as i32)
    }

    /// The atlas between its pixels, 0 outside the glyph.
    fn sample(&self, glyph: Glyph, x: f32, y: f32) -> f32 {
        let at = |x: isize, y: isize| {
            if x < 0 || y < 0 || x >= glyph.width as isize || y >= glyph.height as isize {
                return 0.0;
            }
            let (x, y) = (glyph.x + x as usize, glyph.y + y as usize);
            f32::from(self.atlas[y.min(self.height - 1) * self.width + x.min(self.width - 1)])
        };
        let (left, top) = (x.floor(), y.floor());
        let (fx, fy) = (x - left, y - top);
        let (x, y) = (left as isize, top as isize);
        let upper = at(x, y) * (1.0 - fx) + at(x + 1, y) * fx;
        let lower = at(x, y + 1) * (1.0 - fx) + at(x + 1, y + 1) * fx;
        upper * (1.0 - fy) + lower * fy
    }

    /// Draws `text` with its top left corner at (`x`, `y`), giving `put` each
    /// pixel: its colour and how solid it is.
    pub fn draw(
        &self,
        text: &str,
        size: f32,
        (x, y): (i32, i32),
        colour: [u8; 3],
        mut put: impl FnMut(i32, i32, [u8; 3], u32),
    ) {
        let scale = size / SIZE;
        for (glyph, pen, _) in self.laid(text) {
            let left = x as f32 + (pen + glyph.left) * scale;
            let top = y as f32 + glyph.top * scale;
            let right = left + glyph.width as f32 * scale;
            let bottom = top + glyph.height as f32 * scale;
            for py in top.floor() as i32..bottom.ceil() as i32 {
                for px in left.floor() as i32..right.ceil() as i32 {
                    let value = self.sample(
                        glyph,
                        (px as f32 + 0.5 - left) / scale - 0.5,
                        (py as f32 + 0.5 - top) / scale - 0.5,
                    );
                    // The lower half of the range is the dark outline fading
                    // in, the upper half the letter fading in over it.
                    let alpha = (value * 2.0).min(255.0);
                    if alpha < 1.0 {
                        continue;
                    }
                    let ink = (value * 2.0 - 255.0).max(0.0) / 255.0;
                    let shade = colour.map(|c| (f32::from(c) * ink) as u8);
                    put(px, py, shade, alpha as u32);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two glyphs, "A" and "V", each a solid 4x4 square, drawn closer together.
    fn files() -> (Vec<u8>, Vec<u8>) {
        let mut table = vec![0; 32];
        table[..4].copy_from_slice(&0x0001_1337u32.to_le_bytes());
        table[24] = 1;
        for code in *b"AV" {
            for value in [u16::from(code), 4, 4, 0, 0, 0, 0, 5 * 16] {
                table.extend(value.to_le_bytes());
            }
        }
        for value in [u16::from(b'A'), u16::from(b'V'), (-16i16) as u16] {
            table.extend(value.to_le_bytes());
        }
        let mut atlas = vec![0; 128];
        atlas[..4].copy_from_slice(b"DDS ");
        atlas[12] = 4;
        atlas[16] = 4;
        atlas[88] = 8;
        atlas.extend([255; 16]);
        (table, atlas)
    }

    #[test]
    fn lays_out_with_kerning_and_refuses_damaged_files() {
        let (table, atlas) = files();
        let font = GameFont::read(&table, &atlas).unwrap();
        assert!(font.covers("AVA") && !font.covers("AB"));
        assert_eq!(font.measure("AV", SIZE), (9, 23), "5 and 5, less the pair's 1");
        assert_eq!(font.measure("VA", SIZE).0, 10);
        let mut solid = 0;
        font.draw("A", SIZE, (0, 0), [200, 0, 0], |_, _, colour, alpha| {
            solid += usize::from((colour, alpha) == ([200, 0, 0], 255));
        });
        assert_eq!(solid, 16);
        for cut in 0..table.len() {
            assert!(GameFont::read(&table[..cut], &atlas).is_none_or(|f| !f.covers("AV")));
        }
        assert!(GameFont::read(&table, &atlas[..140]).is_none());
    }
}
