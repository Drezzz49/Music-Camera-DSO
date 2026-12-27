//! The game's own interface art, read from the installed client.
//!
//! The artwork belongs to the game's publisher, so none of it is part of this
//! project. It is read from the client's download cache on this PC and a copy of
//! the few files we need is kept next to the settings (the cache lives in
//! `%TEMP%`, which Windows may clean up).
//!
//! Everything read here is treated as untrusted: bad data gives `None`.

use crate::gamefont::{self, GameFont};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Frames and the title plate.
pub const DECO: &str = "deco_elemente_5.dds";
pub const BUTTON: &str = "button_blue.dds";
pub const ICONS: &str = "button_general_icons.dds";
/// The stone surface of the game's windows.
pub const STONE: &str = "struktur.dds";
/// Boxes to type or choose in.
pub const BOX: &str = "settingswindow_buttons.dds";
pub const BOX_INSET: &str = "settingswindow_button_inset.dds";
/// The knob of a slider, and its bar.
pub const RADIO_ON: &str = "radiobutton_pressed.dds";
pub const BARS: &str = "progressbar.dds";
pub const TOOLTIP: &str = "tooltip_frame.dds";
/// Only the ornate edge of a frame, in silver.
pub const EDGE: &str = "hint_frame.dds";

const NAMES: [&str; 10] = [DECO, BUTTON, ICONS, STONE, BOX, BOX_INSET, RADIO_ON, BARS, TOOLTIP, EDGE];
/// Far more than any of these textures, or a bundle's index, needs.
const LIMIT: usize = 16 << 20;
/// The font's atlas is just over that.
const FONT_LIMIT: usize = 32 << 20;

pub struct Image {
    pub width: usize,
    pub height: usize,
    /// Straight (not premultiplied) alpha.
    pub rgba: Vec<u8>,
}

pub type Images = HashMap<&'static str, Image>;

/// The textures found, or `None` without even the basic ones.
pub fn load(copies: &Path) -> Option<Images> {
    let mut files: HashMap<&'static str, Vec<u8>> = NAMES.into_iter()
        .filter_map(|name| Some((name, fs::read(copies.join(name)).ok()?)))
        .collect();
    if files.len() < NAMES.len() {
        let game = std::env::temp_dir().join("DSOClient");
        extract(&game, &mut files);
        // A copy that can't be written only means we search again next time.
        if fs::create_dir_all(copies).is_ok() {
            for (name, data) in &files {
                let _ = fs::write(copies.join(name), data);
            }
        }
    }
    load_font(copies, &std::env::temp_dir().join("DSOClient"));
    let images: Images = NAMES.into_iter().filter_map(|name| Some((name, decode(files.get(name)?)?))).collect();
    images.contains_key(DECO).then_some(images)
}

/// The game's font, from our copies or else from the client, keeping copies.
fn load_font(copies: &Path, game: &Path) {
    if gamefont::GAME.get().is_some() {
        return;
    }
    let names = [gamefont::TABLE, gamefont::ATLAS];
    let mut found: [Option<Vec<u8>>; 2] = names.map(|name| fs::read(copies.join(name)).ok());
    if found.iter().any(Option::is_none) {
        for path in bundles(&[game]) {
            let _ = walk_bundle(
                &path,
                FONT_LIMIT,
                |name| {
                    let folders: [&[u8]; 2] = [b"export_win32/ui/", b"export_win32/textures/ui/"];
                    let short = folders.into_iter().find_map(|f| name.strip_prefix(f))?;
                    names.iter().position(|n| n.as_bytes() == short)
                },
                |at, data| {
                    if found[at].is_none() {
                        let _ = fs::create_dir_all(copies);
                        let _ = fs::write(copies.join(names[at]), &data);
                        found[at] = Some(data);
                    }
                },
            );
            if found.iter().all(Option::is_some) {
                break;
            }
        }
    }
    let [Some(table), Some(atlas)] = found else { return };
    if let Some(font) = GameFont::read(&table, &atlas) {
        let _ = gamefont::GAME.set(font);
    }
}

/// The newest version of every asset bundle in the client's cache and copies of it.
fn bundles(folders: &[&Path]) -> Vec<PathBuf> {
    let mut newest = HashMap::new();
    for entry in folders.iter().flat_map(fs::read_dir).flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        // e.g. bundles_required_bundle0.nb._<hash>
        let Some((bundle, _)) = name.split_once(".nb._") else {
            continue;
        };
        let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
            continue;
        };
        let best = newest.entry(bundle.to_owned()).or_insert((modified, entry.path()));
        if modified > best.0 {
            *best = (modified, entry.path());
        }
    }
    // The interface art is in the required bundles, so look there first.
    let mut list: Vec<(String, PathBuf)> = newest.into_iter().map(|(name, (_, path))| (name, path)).collect();
    list.sort_by_key(|(name, _)| (!name.contains("required"), name.clone()));
    list.into_iter().map(|(_, path)| path).collect()
}

fn extract(game: &Path, files: &mut HashMap<&'static str, Vec<u8>>) {
    for path in bundles(&[game]) {
        if files.len() == NAMES.len() {
            break;
        }
        let _ = walk_bundle(
            &path,
            LIMIT,
            |name| {
                let rest = name.strip_prefix(b"export_win32/textures/")?;
                let short = rest.strip_prefix(b"ui/").or_else(|| rest.strip_prefix(b"icons/"))?;
                NAMES.into_iter().find(|n| n.as_bytes() == short)
            },
            |name, data| {
                files.entry(name).or_insert(data);
            },
        );
    }
}

fn u32_at(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
}

/// A bundle is a header, a list of names, a table of 44-byte entries (the last
/// eight being size and offset) and then the files, each usually zlib packed.
/// `found` is given the name, position and packed size of every file.
fn index_bundle(path: &Path, mut found: impl FnMut(&[u8], u64, usize)) -> Option<()> {
    let mut file = File::open(path).ok()?;
    let mut head = [0u8; 24];
    file.read_exact(&mut head).ok()?;
    let count = u32_at(&head, 8)?;
    let names_at = u32_at(&head, 12)?;
    let table_at = u32_at(&head, 16)?;
    let data_at = u32_at(&head, 20)?;
    if data_at > LIMIT {
        return None;
    }
    let mut index = vec![0; data_at];
    file.seek(SeekFrom::Start(0)).ok()?;
    file.read_exact(&mut index).ok()?;

    let mut at = names_at;
    for entry in 0..count {
        let length = u16::from_le_bytes(index.get(at..at + 2)?.try_into().ok()?) as usize;
        let name = index.get(at + 2..at + 2 + length)?;
        at += 2 + length;
        let row = table_at.checked_add(entry.checked_mul(44)?)?;
        let size = u32_at(&index, row + 36)?;
        let offset = u32_at(&index, row + 40)?;
        found(name, (data_at + offset) as u64, size);
    }
    Some(())
}

/// Reads one file of a bundle and unpacks it, refusing more than `limit` bytes.
fn read_packed(file: &mut File, offset: u64, size: usize, limit: usize) -> Option<Vec<u8>> {
    if size > limit {
        return None;
    }
    let mut blob = vec![0; size];
    file.seek(SeekFrom::Start(offset)).ok()?;
    file.read_exact(&mut blob).ok()?;
    if blob.starts_with(b"__ZN") {
        blob = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(blob.get(8..)?, limit).ok()?;
    }
    Some(blob)
}

/// `wanted` picks files by name; each one picked is unpacked and given to `found`.
fn walk_bundle<T>(
    path: &Path,
    limit: usize,
    mut wanted: impl FnMut(&[u8]) -> Option<T>,
    mut found: impl FnMut(T, Vec<u8>),
) -> Option<()> {
    let mut picked = Vec::new();
    index_bundle(path, |name, offset, size| {
        if let Some(key) = wanted(name) {
            picked.push((key, offset, size));
        }
    })?;
    let mut file = File::open(path).ok()?;
    for (key, offset, size) in picked {
        if let Some(data) = read_packed(&mut file, offset, size, limit) {
            found(key, data);
        }
    }
    Some(())
}

fn rgb565(c: u16) -> [u32; 3] {
    let (r, g, b) = (u32::from(c >> 11), u32::from((c >> 5) & 63), u32::from(c & 31));
    [(r << 3) | (r >> 2), (g << 2) | (g >> 4), (b << 3) | (b >> 2)]
}

/// Decodes the top level of a DXT1, DXT3 or DXT5 `.dds` file.
fn decode(dds: &[u8]) -> Option<Image> {
    if !dds.starts_with(b"DDS ") {
        return None;
    }
    let (height, width) = (u32_at(dds, 12)?, u32_at(dds, 16)?);
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return None;
    }
    let kind = dds.get(84..88)?;
    let size = match kind {
        b"DXT1" => 8,
        b"DXT3" | b"DXT5" => 16,
        _ => return None,
    };
    let (across, down) = (width.div_ceil(4), height.div_ceil(4));
    let blocks = dds.get(128..128 + across * down * size)?;
    let mut rgba = vec![0; width * height * 4];

    for (n, block) in blocks.chunks_exact(size).enumerate() {
        let colour = &block[size - 8..];
        let c0 = u16::from_le_bytes([colour[0], colour[1]]);
        let c1 = u16::from_le_bytes([colour[2], colour[3]]);
        let bits = u32::from_le_bytes(colour[4..8].try_into().ok()?);
        let (a, b) = (rgb565(c0), rgb565(c1));
        let mix = |p: u32, q: u32| std::array::from_fn::<u32, 3, _>(|i| (a[i] * p + b[i] * q) / (p + q));
        // Only DXT1 has the three-colour mode with a transparent fourth entry.
        let punch_through = kind == b"DXT1" && c0 <= c1;
        let palette = if punch_through {
            [a, b, mix(1, 1), [0; 3]]
        } else {
            [a, b, mix(2, 1), mix(1, 2)]
        };
        let alpha = block_alpha(kind, &block[..8])?;

        for (i, &solid) in alpha.iter().enumerate() {
            let (x, y) = ((n % across) * 4 + i % 4, (n / across) * 4 + i / 4);
            if x >= width || y >= height {
                continue;
            }
            let index = ((bits >> (2 * i)) & 3) as usize;
            let opacity = if punch_through && index == 3 { 0 } else { solid };
            let [r, g, b] = palette[index].map(|v| v as u8);
            rgba[(y * width + x) * 4..][..4].copy_from_slice(&[r, g, b, opacity]);
        }
    }
    Some(Image { width, height, rgba })
}

fn block_alpha(kind: &[u8], block: &[u8]) -> Option<[u8; 16]> {
    let all = u64::from_le_bytes(block.try_into().ok()?);
    Some(match kind {
        b"DXT3" => std::array::from_fn(|i| ((all >> (4 * i)) & 15) as u8 * 17),
        b"DXT5" => {
            let (a0, a1) = (u32::from(block[0]), u32::from(block[1]));
            let table: [u32; 8] = std::array::from_fn(|i| {
                let i = i as u32;
                match i {
                    0 => a0,
                    1 => a1,
                    _ if a0 > a1 => ((8 - i) * a0 + (i - 1) * a1) / 7,
                    6 => 0,
                    7 => 255,
                    _ => ((6 - i) * a0 + (i - 1) * a1) / 5,
                }
            });
            let bits = all >> 16;
            std::array::from_fn(|i| table[((bits >> (3 * i)) & 7) as usize] as u8)
        }
        _ => [255; 16],
    })
}
