//! The music the camera moves to, on top of the game, each part by itself: the
//! bass of the last seconds with the camera's beats over it, as in the
//! window; how many beats a minute there are; and the name of the song.

use crate::layout::Point;
use crate::music::{self, AHEAD, Music, Picture, SHOWN};
use crate::overlay::{self, Area, Canvas, Rgb, Writer};
use crate::settings::Element;
use std::cell::RefCell;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow};

/// How often it is drawn, in milliseconds.
pub const EACH: u32 = 33;
/// The size of the graph on a 1080 pixel high game, unless a side was pulled.
const WIDTH: i32 = 360;
const HEIGHT: f32 = 64.0;
/// The widest a text gets there.
const WIDEST: f32 = 800.0;
/// How solid the waves to come are.
const EXPECTED: u8 = 110;

/// Shows one of `Element::MUSIC` at its place. Without `element`, or while no
/// song plays, it is hidden. `scale` is that of the game.
pub fn update(index: usize, window: HWND, element: Option<&Element>, music: &Music, at: Point, scale: f32) {
    /// The text that is shown, if it is one, and how.
    type Look = (String, Element, Point, f32);
    thread_local! {
        static LOOKS: RefCell<[Option<Look>; Element::MUSIC.len()]> = const { RefCell::new([const { None }; _]) };
    }
    let song = element.and_then(|_| music::status().song);
    let look = element.zip(song).map(|(e, song)| (text(index, music::tempo(), song), e.clone(), at, scale));
    let (same, was) = LOOKS.with_borrow(|l| (l[index] == look, l[index].is_some()));
    // The graph is always moving.
    if same && (index != Element::GRAPH || look.is_none()) {
        return;
    }
    let canvas = look.as_ref().and_then(|(text, element, ..)| {
        let scale = scale * element.scale as f32 / 100.0;
        if index == Element::GRAPH { Some(graph(&music::picture(music), element, element.width, scale)) } else { label(text, index, element, scale) }
    });
    // SAFETY: the window is this thread's own.
    unsafe {
        if let (Some(canvas), Some(element)) = (&canvas, element) {
            let left = at.x - element.align.before(canvas.width as i32);
            overlay::present(window, Point { x: left, y: at.y }, canvas);
        }
        if canvas.is_some() != was || canvas.is_none() {
            ShowWindow(window, if canvas.is_some() { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }
    LOOKS.with_borrow_mut(|l| l[index] = look);
}

fn text(index: usize, tempo: Option<f32>, song: String) -> String {
    match index {
        Element::GRAPH => String::new(),
        // Without a number until the beat is found.
        Element::TEMPO => tempo.map_or("- BPM".to_owned(), |t| format!("{t:.0} BPM")),
        _ => song,
    }
}

/// What one looks like while it is being placed, where `scale` has its own size
/// in it. Windows lets the mouse through where there is nothing, so it gets a
/// faint background.
pub fn sample(index: usize, element: &Element, width: i32, scale: f32) -> Option<Canvas> {
    let mut canvas = if index == Element::GRAPH {
        // A beat every half second.
        let wave = |ago: f32| (ago, (-(0.3 - ago).rem_euclid(0.5) * 7.0).exp());
        let picture = Picture {
            sound: (0..400).rev().map(|i| wave(i as f32 / 100.0)).collect(),
            expected: (1..100).map(|i| wave(i as f32 / -100.0)).collect(),
            beats: (-2..8).map(|i| 0.3 + i as f32 * 0.5).collect(),
        };
        graph(&picture, element, width, scale)
    } else {
        let song = music::status().song.unwrap_or_else(|| "Artist - Name of the song".to_owned());
        label(&text(index, Some(120.0), song), index, element, scale)?
    };
    canvas.pixels.iter_mut().filter(|p| p[3] == 0).for_each(|p| *p = [0, 0, 0, 90]);
    Some(canvas)
}

fn outline(element: &Element, scale: f32) -> f32 {
    (element.outline as f32 * scale).round()
}

/// Draws the text with nothing behind it.
fn label(text: &str, index: usize, element: &Element, scale: f32) -> Option<Canvas> {
    let scale = overlay::limited(scale);
    let mut writer = Writer::new((WIDEST * scale) as usize, (48.0 * scale) as usize)?;
    writer.font((if index == Element::TEMPO { 28.0 } else { 22.0 } * scale).round() as i32, true);
    let text = writer.fit(text, WIDEST * scale - 4.0);
    // The number is always as wide, so that it stays in place whatever it is.
    let widest = if index == Element::TEMPO { "000 BPM" } else { text.as_str() };
    let ((width, height), by) = (writer.measure(widest), outline(element, scale));
    // The letters have a small shadow of their own.
    let edge = by as i32 + 2;
    let mut canvas = Canvas::new((width.max(1) + 2 * edge) as usize, (height.max(1) + 2 * edge) as usize);
    let spare = width.max(1) - writer.measure(&text).0;
    let x = edge + element.align.before(spare);
    writer.write(&mut canvas, x, edge, &text, element.colours[0]);
    outlined(&mut canvas, by);
    Some(canvas)
}

/// Puts a dark edge so many pixels thick around all that was drawn.
fn outlined(canvas: &mut Canvas, by: f32) {
    if by < 1.0 {
        return;
    }
    let reach = by as i32 + 1;
    let around: Vec<(i32, i32, f32)> = (-reach..=reach)
        .flat_map(|y| (-reach..=reach).map(move |x| (x, y, (by + 0.5 - (x as f32).hypot(y as f32)).clamp(0.0, 1.0))))
        .filter(|a| a.2 > 0.0)
        .collect();
    let (width, height) = (canvas.width as i32, canvas.height as i32);
    let mut edge = vec![0u8; canvas.pixels.len()];
    for (i, pixel) in canvas.pixels.iter().enumerate().filter(|p| p.1[3] > 0) {
        let (px, py) = (i as i32 % width, i as i32 / width);
        for &(dx, dy, much) in &around {
            let (x, y) = (px + dx, py + dy);
            if (0..width).contains(&x) && (0..height).contains(&y) {
                let to = &mut edge[(y * width + x) as usize];
                *to = (*to).max((f32::from(pixel[3]) * much) as u8);
            }
        }
    }
    for (pixel, edge) in canvas.pixels.iter_mut().zip(edge) {
        // Black below what is there, which already has its light in it.
        pixel[3] += (u32::from(edge) * u32::from(255 - pixel[3]) / 255) as u8;
    }
}

/// Draws the sound, that to come and the beats, with nothing behind them. The
/// line for now stays in place, and each beat crosses it as it comes.
fn graph(picture: &Picture, element: &Element, width: i32, scale: f32) -> Canvas {
    let scale = overlay::limited(scale);
    let width = if width == 0 { WIDTH } else { width };
    let (width, height) = ((width as f32 * scale).round(), (HEIGHT * scale).round());
    let across = |ago: f32| music::across(ago) * width;
    let by = outline(element, scale);
    let room = height - 3.0 * scale - by;
    let [waves, beats, now] = element.colours;
    let mut parts: Vec<(Area, Rgb, u8)> = Vec::new();
    for (all, end, alpha) in [(&picture.sound, 0.0, 255), (&picture.expected, -AHEAD, EXPECTED)] {
        for (i, &(ago, loud)) in all.iter().enumerate().filter(|(_, s)| s.0 <= SHOWN) {
            // Up to the next, so that there are no gaps. Not over a pause, though.
            let next = all.get(i + 1).map_or(end, |s| s.0).max(ago - 0.1);
            let area = [across(ago).round(), height - loud.clamp(0.0, 1.0) * room, across(next).round(), height];
            if area[2] > area[0] && area[3] - area[1] >= 0.5 {
                parts.push((area, waves, alpha));
            }
        }
    }
    let thick = (1.5 * scale).round().max(1.0);
    let line = |ago: f32, thick: f32, colour: Rgb| {
        let at = (across(ago) - thick / 2.0).round();
        ([at, 0.0, at + thick, height], colour, 255)
    };
    parts.extend(picture.beats.iter().map(|&ago| line(ago, thick, beats)));
    parts.push(line(0.0, thick + scale.round().max(1.0), now));

    let mut canvas = Canvas::new(width as usize, height as usize);
    if by >= 1.0 {
        for ([left, top, right, bottom], ..) in &parts {
            canvas.fill([left - by, top - by, right + by, *bottom], [0, 0, 0], 255);
        }
    }
    for (area, colour, alpha) in parts {
        canvas.fill(area, colour, alpha);
    }
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Align;

    const SONG: usize = 2;

    fn opaque([r, g, b]: Rgb) -> [u8; 4] {
        [b, g, r, 255]
    }

    #[test]
    fn beats_go_from_the_right_over_now_to_the_left() {
        // Loud for the second before the last one, a beat three seconds ago and
        // one in half a second, with more sound expected after that.
        let picture = Picture {
            sound: (0..400).rev().map(|i| (i as f32 / 100.0, f32::from(u8::from((100..200).contains(&i))))).collect(),
            expected: (60..100).map(|i| (i as f32 / -100.0, 1.0)).collect(),
            beats: vec![3.0, -0.5],
        };
        let mut element = Element::usual(Element::GRAPH);
        let [blue, gold, red] = element.colours.map(opaque);
        let canvas = graph(&picture, &element, 500, 1.0);
        assert_eq!((canvas.width, canvas.height), (500, 64));
        let at = |x: usize| canvas.pixels[40 * 500 + x];
        assert_eq!((at(250), at(350), at(150)), (blue, [0; 4], [0; 4]));
        assert_eq!((at(100), at(450), at(400), at(0)), (gold, gold, red, [0; 4]));
        assert!((205..300).all(|x| at(x) == blue), "without gaps");
        assert_eq!((at(480)[3], at(430)), (EXPECTED, [0; 4]), "fainter, as it is only expected");
        // Its own colour, with a dark edge.
        element.colours[1] = [1, 2, 3];
        element.outline = 4;
        let canvas = graph(&picture, &element, 500, 1.0);
        let at = |x: usize| canvas.pixels[40 * 500 + x];
        assert_eq!((at(100), at(96), at(90)), ([3, 2, 1, 255], [0, 0, 0, 255], [0; 4]));
    }

    #[test]
    fn texts_have_their_own_colour_and_edge() {
        let mut element = Element::usual(Element::TEMPO);
        let said = |tempo| text(Element::TEMPO, tempo, String::new());
        assert_eq!((said(None), said(Some(127.6))), ("- BPM".to_owned(), "128 BPM".to_owned()));
        let sizes = [None, Some(99.0), Some(180.0)].map(|t| label(&said(t), Element::TEMPO, &element, 1.0).unwrap().width);
        assert!(sizes[0] == sizes[1] && sizes[1] == sizes[2]);
        // A shorter number starts or ends where the longest does.
        let sides = |align| {
            let canvas = label("99 BPM", Element::TEMPO, &Element { align, ..element.clone() }, 1.0).unwrap();
            let used = |x: &usize| (0..canvas.height).any(|y| canvas.pixels[y * canvas.width + x][3] > 0);
            ((0..canvas.width).find(used).unwrap(), canvas.width - 1 - (0..canvas.width).rfind(used).unwrap())
        };
        let [left, centre, right] = Align::ALL.map(sides);
        assert!(left.0 < centre.0 && centre.0 < right.0 && left.1 > centre.1 && centre.1 > right.1, "{left:?} {centre:?} {right:?}");
        element.colours[0] = [0, 255, 0];
        let covered = |outline| {
            let element = Element { outline, ..element.clone() };
            let canvas = label("A - B", SONG, &element, 1.0).unwrap();
            assert!(canvas.pixels.iter().any(|p| p[1] > 200 && p[2] < 50), "green");
            canvas.pixels.iter().filter(|p| p[3] > 128).count()
        };
        assert!(covered(0) < covered(2) && covered(2) < covered(6));
        let long = label(&"long ".repeat(100), SONG, &element, 1.0).unwrap();
        assert!(long.width <= 820, "{}", long.width);
        for index in 0..Element::MUSIC.len() {
            let placed = sample(index, &Element::usual(index), 0, 2.0).unwrap();
            assert!(placed.pixels.iter().all(|p| p[3] > 0), "it can be grabbed anywhere");
        }
    }

    /// Draws them to `music.png` in `MUSIC_CAMERA_PREVIEW`, as they are at first
    /// and with other colours and edges.
    #[test]
    #[ignore]
    fn draws_the_music() {
        let Some(folder) = std::env::var_os("MUSIC_CAMERA_PREVIEW").map(std::path::PathBuf::from) else { return };
        let (width, height) = (760, 640);
        let mut image = [70, 90, 60, 255].repeat(width * height);
        let mut top = 8;
        for changed in [false, true] {
            for index in 0..Element::MUSIC.len() {
                let mut element = Element::usual(index);
                if changed {
                    element.outline = 5;
                    element.colours = [[220, 90, 255], [255, 255, 255], [90, 255, 130]];
                }
                let canvas = sample(index, &element, 0, 1.6).unwrap();
                for (i, &[b, g, r, a]) in canvas.pixels.iter().enumerate().filter(|p| *p.1 != [0, 0, 0, 90]) {
                    let to = &mut image[4 * ((top + i / canvas.width) * width + 8 + i % canvas.width)..][..3];
                    for (to, c) in to.iter_mut().zip([r, g, b]) {
                        *to = (u32::from(c) + u32::from(*to) * (255 - u32::from(a)) / 255) as u8;
                    }
                }
                top += canvas.height + 8;
            }
        }
        let file = std::fs::File::create(folder.join("music.png")).unwrap();
        let mut encoder = png::Encoder::new(file, width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().unwrap().write_image_data(&image).unwrap();
    }
}
