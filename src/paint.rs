//! Not part of the program: turns a frame of the interface into a PNG, so tests
//! can show what it looks like without opening a window.

use eframe::egui::{self, ClippedPrimitive, Color32, TextureId, epaint};
use std::collections::HashMap;
use std::path::Path;

#[derive(Default)]
pub struct Painter(HashMap<TextureId, egui::ColorImage>);

impl Painter {
    pub fn textures(&mut self, delta: &mut egui::TexturesDelta) {
        for (id, changes) in std::mem::take(&mut delta.set) {
            for change in changes {
                let egui::ImageData::Color(image) = change.image;
                match change.pos {
                    None => {
                        self.0.insert(id, (*image).clone());
                    }
                    Some([left, top]) => {
                        let Some(whole) = self.0.get_mut(&id) else { continue };
                        for (row, line) in image.pixels().chunks(image.width()).enumerate() {
                            let at = (top + row) * whole.width() + left;
                            whole.pixels_mut()[at..at + line.len()].copy_from_slice(line);
                        }
                    }
                }
            }
        }
        delta.free.clear();
    }

    pub fn save(&self, meshes: &[ClippedPrimitive], [width, height]: [usize; 2], file: &Path) {
        let mut screen = vec![[0.0f32; 3]; width * height];
        for clipped in meshes {
            let epaint::Primitive::Mesh(mesh) = &clipped.primitive else {
                continue;
            };
            let Some(texture) = self.0.get(&mesh.texture_id) else {
                continue;
            };
            let clip = clipped.clip_rect;
            for three in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = [0, 1, 2].map(|i| mesh.vertices[three[i] as usize]);
                let area = (b.pos - a.pos).x * (c.pos - a.pos).y - (b.pos - a.pos).y * (c.pos - a.pos).x;
                if area.abs() < 1e-6 {
                    continue;
                }
                let low = a.pos.min(b.pos).min(c.pos).max(clip.min);
                let high = a.pos.max(b.pos).max(c.pos).min(clip.max);
                for y in (low.y.max(0.0) as usize)..(high.y.ceil().max(0.0) as usize).min(height) {
                    for x in (low.x.max(0.0) as usize)..(high.x.ceil().max(0.0) as usize).min(width) {
                        let p = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                        let edge = |q: egui::Pos2, r: egui::Pos2| {
                            ((q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x)) / area
                        };
                        let weights = [edge(b.pos, c.pos), edge(c.pos, a.pos), edge(a.pos, b.pos)];
                        if weights.iter().any(|&w| w < -1e-4) || !clip.contains(p) {
                            continue;
                        }
                        let mix = |f: &dyn Fn(&epaint::Vertex) -> f32| {
                            weights[0] * f(&a) + weights[1] * f(&b) + weights[2] * f(&c)
                        };
                        let wrap = |v: f32, size: usize| ((v.rem_euclid(1.0) * size as f32) as usize).min(size - 1);
                        let u = mix(&|v| v.uv.x).clamp(0.0, 16.0);
                        let v = mix(&|v| v.uv.y).clamp(0.0, 16.0);
                        let texel: Color32 =
                            texture.pixels()[wrap(v, texture.height()) * texture.width() + wrap(u, texture.width())];
                        let channel = |i: usize| mix(&|v| f32::from(v.color[i])) / 255.0 * f32::from(texel[i]);
                        let alpha = channel(3) / 255.0;
                        let pixel = &mut screen[y * width + x];
                        for i in 0..3 {
                            pixel[i] = channel(i) + pixel[i] * (1.0 - alpha);
                        }
                    }
                }
            }
        }
        let bytes: Vec<u8> = screen.iter().flat_map(|p| p.map(|v| v.min(255.0) as u8)).collect();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let out = std::fs::File::create(file).unwrap();
        let mut encoder = png::Encoder::new(out, width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.write_header().unwrap().write_image_data(&bytes).unwrap();
    }
}
