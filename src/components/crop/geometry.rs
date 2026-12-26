//! The crop frame, in pixels of the picture as it is shown: turned and mirrored.

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The part of the frame that is dragged: -1 is the left or top edge, 1 the right or bottom
/// one, 0 neither. Without an edge the whole frame moves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Grip {
    pub x: i32,
    pub y: i32,
}

impl Grip {
    pub fn is_corner(self) -> bool {
        self.x != 0 && self.y != 0
    }
}

pub type Size = (f64, f64);

impl Frame {
    pub fn whole(picture: Size) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: picture.0,
            height: picture.1,
        }
    }

    /// The largest frame of this ratio (width by height), in the middle.
    pub fn with_ratio(picture: Size, ratio: f64) -> Self {
        let width = picture.0.min(picture.1 * ratio);
        let height = width / ratio;
        Self {
            x: (picture.0 - width) / 2.0,
            y: (picture.1 - height) / 2.0,
            width,
            height,
        }
    }

    pub fn moved(self, by: Size, picture: Size) -> Self {
        Self {
            x: (self.x + by.0).clamp(0.0, (picture.0 - self.width).max(0.0)),
            y: (self.y + by.1).clamp(0.0, (picture.1 - self.height).max(0.0)),
            ..self
        }
    }

    /// The frame after its grip was dragged. The opposite edges stay where they are.
    pub fn resized(
        self,
        grip: Grip,
        by: Size,
        picture: Size,
        ratio: Option<f64>,
        min_side: f64,
    ) -> Self {
        let room = |grip, start: f64, length: f64, end: f64| match grip {
            -1 => start + length,
            1 => end - start,
            _ => length,
        };
        let max_width = room(grip.x, self.x, self.width, picture.0);
        let max_height = room(grip.y, self.y, self.height, picture.1);
        let wanted_width = self.width + by.0 * f64::from(grip.x);
        let wanted_height = self.height + by.1 * f64::from(grip.y);

        let (width, height) = match ratio {
            Some(ratio) => {
                let max = max_width.min(max_height * ratio);
                let min = min_side.max(min_side * ratio);
                let width = wanted_width.max(wanted_height * ratio).max(min).min(max);
                (width, width / ratio)
            }
            None => (
                wanted_width.max(min_side).min(max_width),
                wanted_height.max(min_side).min(max_height),
            ),
        };
        Self {
            x: if grip.x < 0 {
                self.x + self.width - width
            } else {
                self.x
            },
            y: if grip.y < 0 {
                self.y + self.height - height
            } else {
                self.y
            },
            width,
            height,
        }
    }

    /// The same part of the picture after a quarter turn clockwise.
    pub fn turned(self, picture: Size) -> Self {
        Self {
            x: picture.1 - self.y - self.height,
            y: self.x,
            width: self.height,
            height: self.width,
        }
    }

    pub fn mirrored(self, picture: Size) -> Self {
        Self {
            x: picture.0 - self.x - self.width,
            ..self
        }
    }

    pub fn scaled(self, by: f64) -> Self {
        Self {
            x: self.x * by,
            y: self.y * by,
            width: self.width * by,
            height: self.height * by,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PICTURE: Size = (400.0, 300.0);
    const FRAME: Frame = Frame {
        x: 100.0,
        y: 50.0,
        width: 200.0,
        height: 100.0,
    };

    #[test]
    fn a_frame_stays_in_the_picture() {
        assert_eq!(FRAME.moved((500.0, -500.0), PICTURE).x, 200.0);
        assert_eq!(FRAME.moved((500.0, -500.0), PICTURE).y, 0.0);
        let grown = FRAME.resized(Grip { x: 1, y: 1 }, (900.0, 900.0), PICTURE, None, 20.0);
        assert_eq!((grown.width, grown.height), (300.0, 250.0));
    }

    #[test]
    fn the_opposite_corner_stays_in_place() {
        let grip = Grip { x: -1, y: -1 };
        for ratio in [None, Some(2.0)] {
            for by in [(30.0, 10.0), (-900.0, -900.0), (900.0, 900.0)] {
                let frame = FRAME.resized(grip, by, PICTURE, ratio, 20.0);
                assert!((frame.x + frame.width - 300.0).abs() < 1e-9);
                assert!((frame.y + frame.height - 150.0).abs() < 1e-9);
                assert!(frame.x >= 0.0 && frame.y >= 0.0);
                assert!(frame.width >= 20.0 && frame.height >= 20.0);
                if let Some(ratio) = ratio {
                    assert!((frame.width / frame.height - ratio).abs() < 1e-9);
                }
            }
        }
    }

    #[test]
    fn four_turns_and_two_mirrors_change_nothing() {
        let mut frame = FRAME;
        let mut picture = PICTURE;
        for _ in 0..4 {
            frame = frame.turned(picture);
            picture = (picture.1, picture.0);
        }
        assert_eq!(frame, FRAME);
        assert_eq!(FRAME.mirrored(PICTURE).mirrored(PICTURE), FRAME);
    }

    #[test]
    fn the_largest_frame_of_a_ratio_is_centered() {
        let square = Frame::with_ratio(PICTURE, 1.0);
        assert_eq!((square.x, square.y), (50.0, 0.0));
        assert_eq!((square.width, square.height), (300.0, 300.0));
    }
}
