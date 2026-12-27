//! Pictures on top of the game that clicks go through, with see-through parts,
//! and what they are drawn with.

use crate::art::Image;
use crate::gamefont::{self, GameFont};
use crate::layout::Point;
use crate::win::wide;
use windows_sys::Win32::Foundation::{HWND, POINT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub type Rgb = [u8; 3];

/// A picture with premultiplied alpha, in the B, G, R, A order Windows wants.
pub struct Canvas {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 4]>,
}

/// left, top, right, bottom
pub type Area = [f32; 4];

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![[0; 4]; width * height],
        }
    }

    pub fn blend(&mut self, x: usize, y: usize, [r, g, b]: Rgb, alpha: u32) {
        if x >= self.width || y >= self.height || alpha == 0 {
            return;
        }
        let pixel = &mut self.pixels[y * self.width + x];
        let keep = 255 - alpha;
        for (channel, value) in pixel.iter_mut().zip([b, g, r, 255]) {
            *channel = ((u32::from(value) * alpha + u32::from(*channel) * keep + 127) / 255) as u8;
        }
    }

    /// The whole pixels covered by `area`.
    fn covered(&self, area: Area) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let to = |v: f32, limit: usize| (v.round().max(0.0) as usize).min(limit);
        (
            to(area[0], self.width)..to(area[2], self.width),
            to(area[1], self.height)..to(area[3], self.height),
        )
    }

    pub fn fill(&mut self, area: Area, colour: Rgb, alpha: u8) {
        let (xs, ys) = self.covered(area);
        for y in ys {
            for x in xs.clone() {
                self.blend(x, y, colour, alpha.into());
            }
        }
    }

    /// Draws `src` (texture pixels) stretched over `to`, smoothly sampled.
    pub fn sprite(&mut self, image: &Image, src: Area, to: Area, tint: Rgb, (flip_x, flip_y): (bool, bool)) {
        let (width, height) = (to[2] - to[0], to[3] - to[1]);
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let (xs, ys) = self.covered(to);
        for y in ys {
            let mut down = ((y as f32 + 0.5 - to[1]) / height).clamp(0.0, 1.0);
            if flip_y {
                down = 1.0 - down;
            }
            let v = (src[1] + down * (src[3] - src[1]) - 0.5).clamp(src[1], src[3] - 1.0);
            for x in xs.clone() {
                let mut across = ((x as f32 + 0.5 - to[0]) / width).clamp(0.0, 1.0);
                if flip_x {
                    across = 1.0 - across;
                }
                let u = (src[0] + across * (src[2] - src[0]) - 0.5).clamp(src[0], src[2] - 1.0);
                let [r, g, b, a] = sample(image, u, v);
                let colour = [
                    (u32::from(r) * u32::from(tint[0]) / 255) as u8,
                    (u32::from(g) * u32::from(tint[1]) / 255) as u8,
                    (u32::from(b) * u32::from(tint[2]) / 255) as u8,
                ];
                self.blend(x, y, colour, a.into());
            }
        }
    }
}

/// Bilinear, weighting by alpha so see-through texels don't darken the edges.
fn sample(image: &Image, u: f32, v: f32) -> [u8; 4] {
    let (x, y) = (u.max(0.0), v.max(0.0));
    let (fx, fy) = (x.fract(), y.fract());
    let mut total = [0.0f32; 4];
    for (dx, wx) in [(0, 1.0 - fx), (1, fx)] {
        for (dy, wy) in [(0, 1.0 - fy), (1, fy)] {
            let tx = (x as usize + dx).min(image.width - 1);
            let ty = (y as usize + dy).min(image.height - 1);
            let texel = &image.rgba[(ty * image.width + tx) * 4..][..4];
            let weight = wx * wy * f32::from(texel[3]);
            for i in 0..3 {
                total[i] += f32::from(texel[i]) * weight;
            }
            total[3] += weight;
        }
    }
    if total[3] < 0.5 {
        return [0; 4];
    }
    let colour = |i: usize| (total[i] / total[3]).round() as u8;
    [colour(0), colour(1), colour(2), total[3].round() as u8]
}

/// Text through GDI: drawn white on black, then used as a stencil.
pub struct Writer {
    dc: HDC,
    bitmap: HBITMAP,
    bits: *const [u8; 4],
    width: usize,
    height: usize,
    font: HFONT,
    /// The height last asked for, for the game's font.
    size: f32,
    /// How many pixels of dark edge to put around the letters.
    pub outline: i32,
}

impl Writer {
    pub fn new(width: usize, height: usize) -> Option<Self> {
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            let (bitmap, bits) = dib(dc, width, height)?;
            SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0x00FF_FFFF);
            Some(Self {
                dc,
                bitmap,
                bits: bits.cast_const(),
                width,
                height,
                font: std::ptr::null_mut(),
                size: 0.0,
                outline: 0,
            })
        }
    }

    /// `bold` is for Windows' font; the game's has one weight.
    pub fn font(&mut self, height: i32, bold: bool) {
        self.size = height as f32;
        let face = wide("Tahoma");
        unsafe {
            let font = CreateFontW(
                -height,
                0,
                0,
                0,
                if bold { 700 } else { 400 },
                0,
                0,
                0,
                0,
                0,
                0,
                ANTIALIASED_QUALITY.into(),
                0,
                face.as_ptr(),
            );
            SelectObject(self.dc, font);
            if !self.font.is_null() {
                DeleteObject(self.font);
            }
            self.font = font;
        }
    }

    /// The game's font, if it has been found and has all of `text`.
    fn game(&self, text: &str) -> Option<&'static GameFont> {
        gamefont::GAME.get().filter(|f| f.covers(text))
    }

    pub fn measure(&self, text: &str) -> (i32, i32) {
        if let Some(font) = self.game(text) {
            return font.measure(text, self.size);
        }
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE { cx: 0, cy: 0 };
        unsafe { GetTextExtentPoint32W(self.dc, text.as_ptr(), text.len() as i32, &mut size) };
        (size.cx, size.cy)
    }

    /// `text`, cut short with dots if it is wider than `room`.
    pub fn fit(&self, text: &str, room: f32) -> String {
        if self.measure(text).0 as f32 <= room {
            return text.to_owned();
        }
        let mut kept = text.to_owned();
        while kept.pop().is_some() {
            let shortened = format!("{}...", kept.trim_end());
            if self.measure(&shortened).0 as f32 <= room {
                return shortened;
            }
        }
        String::new()
    }

    /// Writes with a dark shadow, as the game does, and the outline if one is set.
    pub fn write(&self, canvas: &mut Canvas, x: i32, y: i32, text: &str, colour: Rgb) {
        let by = self.outline;
        if by > 0 {
            for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                self.letters(canvas, x + dx * by, y + dy * by, text, [0, 0, 0]);
            }
            // Twice, as the edge takes some of the letters' own light.
            self.letters(canvas, x, y, text, colour);
        }
        self.letters(canvas, x, y, text, colour);
    }

    fn letters(&self, canvas: &mut Canvas, x: i32, y: i32, text: &str, colour: Rgb) {
        // The game's font comes with its own outline.
        if let Some(font) = self.game(text) {
            font.draw(text, self.size, (x, y), colour, |px, py, colour, alpha| {
                if px >= 0 && py >= 0 {
                    canvas.blend(px as usize, py as usize, colour, alpha);
                }
            });
            return;
        }
        let units: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            PatBlt(self.dc, 0, 0, self.width as i32, self.height as i32, BLACKNESS);
            TextOutW(self.dc, 0, 0, units.as_ptr(), units.len() as i32);
            GdiFlush();
        }
        let (width, height) = self.measure(text);
        let size = (
            (width.max(0) as usize + 2).min(self.width),
            (height.max(0) as usize).min(self.height),
        );
        // Shadow first, then the letters.
        for (offset, colour) in [(1, [0, 0, 0]), (0, colour)] {
            for ty in 0..size.1 {
                for tx in 0..size.0 {
                    let coverage = unsafe { (*self.bits.add(ty * self.width + tx))[1] };
                    let (cx, cy) = (x + tx as i32 + offset, y + ty as i32 + offset);
                    if cx >= 0 && cy >= 0 {
                        canvas.blend(cx as usize, cy as usize, colour, coverage.into());
                    }
                }
            }
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
            DeleteObject(self.font);
        }
    }
}

/// A top-down 32-bit bitmap and its pixels.
unsafe fn dib(dc: HDC, width: usize, height: usize) -> Option<(HBITMAP, *mut [u8; 4])> {
    unsafe {
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width as i32;
        info.bmiHeader.biHeight = -(height as i32);
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        (!bitmap.is_null() && !bits.is_null()).then(|| (bitmap, bits.cast()))
    }
}

pub fn limited(scale: f32) -> f32 {
    scale.clamp(0.4, 4.0)
}

pub fn inset([l, t, r, b]: Area, by: f32) -> Area {
    [l + by, t + by, r - by, b - by]
}

/// Creates the (hidden) overlay window on the calling thread.
pub fn create() -> HWND {
    let class = wide("MusicCameraOverlay");
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let definition = WNDCLASSW {
            lpfnWndProc: Some(DefWindowProcW),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&definition);
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    }
}

pub unsafe fn present(window: HWND, at: Point, canvas: &Canvas) {
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let dc = CreateCompatibleDC(screen);
        if let Some((bitmap, bits)) = dib(dc, canvas.width, canvas.height) {
            std::ptr::copy_nonoverlapping(canvas.pixels.as_ptr(), bits, canvas.pixels.len());
            let old = SelectObject(dc, bitmap);
            let position = POINT { x: at.x, y: at.y };
            let size = SIZE {
                cx: canvas.width as i32,
                cy: canvas.height as i32,
            };
            let origin = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(window, screen, &position, &size, dc, &origin, 0, &blend, ULW_ALPHA);
            SelectObject(dc, old);
            DeleteObject(bitmap);
        }
        DeleteDC(dc);
        ReleaseDC(std::ptr::null_mut(), screen);
    }
}
