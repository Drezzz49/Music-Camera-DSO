//! Where the parts of the music are on the screen, independent of resolution:
//! as fractions of the area the game draws in.

/// A point on the screen, in real pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// The area the game draws in, in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pos {
    pub x: f64,
    pub y: f64,
}

impl Screen {
    pub fn resolve(&self, at: Pos) -> Point {
        Point {
            x: self.left + (at.x * f64::from(self.width)).round() as i32,
            y: self.top + (at.y * f64::from(self.height)).round() as i32,
        }
    }

    /// The reverse of [`Screen::resolve`].
    pub fn locate(&self, point: Point) -> Pos {
        Pos {
            x: f64::from(point.x - self.left) / f64::from(self.width),
            y: f64::from(point.y - self.top) / f64::from(self.height),
        }
    }
}

/// Which part of something its place is that of, and so what stays there when it
/// gets wider: its upper left corner, the middle of its top or its upper right
/// corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

impl Align {
    pub const ALL: [Self; 3] = [Self::Left, Self::Centre, Self::Right];

    /// In the window and in the settings file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Centre => "Centre",
            Self::Right => "Right",
        }
    }

    /// How much of a width is to the left of the place.
    pub fn before(self, width: i32) -> i32 {
        match self {
            Self::Left => 0,
            Self::Centre => width / 2,
            Self::Right => width,
        }
    }
}

/// What can be placed, in the order of `Element::MUSIC`. `Align` says which part
/// of it is at its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Graph,
    Tempo,
    Song,
}

impl Mark {
    pub const ALL: [Self; 3] = [Self::Graph, Self::Tempo, Self::Song];

    pub fn label(self) -> &'static str {
        match self {
            Self::Graph => "Graph",
            Self::Tempo => "BPM",
            Self::Song => "Song",
        }
    }

    /// Its name in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Self::Graph => "GraphCorner",
            Self::Tempo => "TempoCorner",
            Self::Song => "SongCorner",
        }
    }

    fn usual(self) -> Pos {
        let y = match self {
            Self::Graph => 0.64,
            Self::Tempo => 0.60,
            Self::Song => 0.56,
        };
        Pos { x: 0.290, y }
    }

    /// Has no width of its own to set: pulling a side changes its size.
    pub fn keeps_shape(self) -> bool {
        self != Self::Graph
    }
}

/// The places the user has chosen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    moved: [Option<Pos>; Mark::ALL.len()],
}

impl Layout {
    pub fn moved(&self, mark: Mark) -> Option<Pos> {
        self.moved[mark as usize]
    }

    pub fn set(&mut self, mark: Mark, at: Option<Pos>) {
        self.moved[mark as usize] = at;
    }

    pub fn point(&self, mark: Mark, screen: Screen) -> Point {
        screen.resolve(self.moved(mark).unwrap_or(mark.usual()))
    }

    /// Records that `mark` is at `point`, or forgets it if that is its usual place.
    pub fn place(&mut self, mark: Mark, point: Point, screen: Screen) {
        self.moved[mark as usize] = (point != screen.resolve(mark.usual())).then(|| screen.locate(point));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_follow_the_size_of_the_game() {
        let small = Screen { left: 100, top: 50, width: 1280, height: 720 };
        let large = Screen { left: 0, top: 0, width: 2560, height: 1440 };
        let mut layout = Layout::default();
        layout.place(Mark::Tempo, Point { x: 100 + 960, y: 50 + 72 }, small);
        assert_eq!(layout.point(Mark::Tempo, small), Point { x: 1060, y: 122 });
        assert_eq!(layout.point(Mark::Tempo, large), Point { x: 1920, y: 144 });
        assert_eq!(layout.moved(Mark::Graph), None);
        let usual = Layout::default().point(Mark::Tempo, small);
        layout.place(Mark::Tempo, usual, small);
        assert_eq!(layout, Layout::default());
    }
}
