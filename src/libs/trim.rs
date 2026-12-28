//! Trimmed lines of vector animations, and lines behind their filling. ThorVG draws them but
//! doesn't tell of either, so [`mark`] writes that into the dashes of the lines before ThorVG
//! gets the file: it works those out for every frame, and tells them.

use serde_json::{Value, json};

/// The first dash of a marked line is this and what applies of the ones below. No drawing is
/// that large.
const MARK: f32 = 700_000.0;
const IS_TRIMMED: u8 = 1;
const ONE_BY_ONE: u8 = 2;
const IS_BEHIND: u8 = 4;
/// Pieces that a curve is measured in.
const PIECES: usize = 32;

pub type Point = (f32, f32);

/// The animation with the trims of its lines in their dashes, for reading and not for drawing.
pub fn mark(json: &[u8]) -> Option<Vec<u8>> {
    let mut file: Value = serde_json::from_slice(json).ok()?;
    walk(&mut file);
    serde_json::to_vec(&file).ok()
}

fn walk(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            if let Some(Value::Array(shapes)) = fields.get_mut("shapes") {
                mark_lines(shapes, None);
            }
            fields.values_mut().for_each(walk);
        }
        Value::Array(items) => items.iter_mut().for_each(walk),
        _ => {}
    }
}

/// A trim cuts the lines of its own list, and those of the groups before it.
fn mark_lines(items: &mut [Value], outer: Option<&Value>) {
    let kind = |item: &Value| item["ty"].as_str().map(str::to_owned);
    let own = items
        .iter()
        .rposition(|item| kind(item).as_deref() == Some("tm") && item["hd"] != json!(true));
    let trim = own.map(|index| items[index].clone());
    let first_fill = items.iter().position(is_filled);
    for (index, item) in items.iter_mut().enumerate() {
        match kind(item).as_deref() {
            Some("gr") => {
                let is_before = own.is_some_and(|own| index < own);
                let trim = trim.as_ref().filter(|_| is_before).or(outer);
                if let Some(Value::Array(inner)) = item.get_mut("it") {
                    mark_lines(inner, trim);
                }
            }
            Some("st" | "gs") => {
                let trim = trim.as_ref().or(outer);
                let is_behind = first_fill.is_some_and(|fill| fill < index);
                if trim.is_some() || is_behind {
                    item["d"] = dashes(trim, is_behind, &item["d"]);
                }
            }
            _ => {}
        }
    }
}

/// Whether this fills what comes before it, or holds something that does.
fn is_filled(item: &Value) -> bool {
    match item["ty"].as_str() {
        Some("fl" | "gf") => true,
        Some("gr") => item["it"]
            .as_array()
            .is_some_and(|inner| inner.iter().any(is_filled)),
        _ => false,
    }
}

fn dashes(trim: Option<&Value>, is_behind: bool, own: &Value) -> Value {
    let still = |number: f32| json!({"a": 0, "k": number});
    let part = |name: &str, usual: f32| match trim.map(|trim| &trim[name]) {
        None | Some(Value::Null) => still(usual),
        Some(part) => part.clone(),
    };
    let own = own.as_array().map_or(&[][..], Vec::as_slice);
    let is_offset = |dash: &&Value| dash["n"] == json!("o");
    let offset = match (trim, own.iter().find(is_offset)) {
        (None, Some(offset)) => offset["v"].clone(),
        _ => part("o", 0.0),
    };
    let mut marks = 0;
    for (applies, mark) in [
        (trim.is_some(), IS_TRIMMED),
        (trim.is_some_and(|trim| trim["m"] == json!(2)), ONE_BY_ONE),
        (is_behind, IS_BEHIND),
    ] {
        marks |= if applies { mark } else { 0 };
    }
    let mut dashes = vec![
        json!({"n": "d", "v": still(MARK + f32::from(marks))}),
        json!({"n": "g", "v": part("s", 0.0)}),
        json!({"n": "d", "v": part("e", 100.0)}),
        json!({"n": "g", "v": still(1.0)}),
    ];
    dashes.extend(own.iter().filter(|dash| !is_offset(dash)).cloned());
    dashes.push(json!({"n": "o", "v": offset}));
    Value::Array(dashes)
}

/// Which part of a line is there, from 0 to 1; past 1 it goes on from the start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trim {
    from: f32,
    to: f32,
    is_together: bool,
}

/// What [`mark`] wrote, and the dashes that a line has of its own.
#[derive(Debug, Default, PartialEq)]
pub struct Marks<'a> {
    pub trim: Option<Trim>,
    pub is_behind: bool,
    pub dashes: &'a [f32],
    pub offset: f32,
}

pub fn read(dashes: &[f32], offset: f32) -> Marks<'_> {
    let plain = Marks {
        dashes,
        offset,
        ..Marks::default()
    };
    let &[mark, from, to, _, ref own @ ..] = dashes else {
        return plain;
    };
    if !(MARK..MARK + 8.0).contains(&mark) {
        return plain;
    }
    let marks = (mark - MARK) as u8;
    let mut read = Marks {
        is_behind: marks & IS_BEHIND != 0,
        dashes: own,
        ..plain
    };
    if marks & IS_TRIMMED != 0 {
        let share = |percent: f32| (percent / 100.0).clamp(0.0, 1.0);
        let (from, to) = (share(from).min(share(to)), share(from).max(share(to)));
        let turn = (offset / 360.0).rem_euclid(1.0);
        read.offset = 0.0;
        read.trim = Some(Trim {
            from: from + turn,
            to: to + turn,
            is_together: marks & ONE_BY_ONE == 0,
        });
    }
    read
}

/// One line without gaps, all of it as curves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub start: Point,
    pub curves: Vec<[Point; 3]>,
    pub is_closed: bool,
}

impl Line {
    pub fn end(&self) -> Point {
        self.curves.last().map_or(self.start, |curve| curve[2])
    }

    pub fn line_to(&mut self, to: Point) {
        let from = self.end();
        self.curves
            .push([mix(from, to, 1.0 / 3.0), mix(from, to, 2.0 / 3.0), to]);
    }

    fn lengths(&self) -> Vec<f32> {
        let mut from = self.start;
        let mut lengths = Vec::with_capacity(self.curves.len());
        for curve in &self.curves {
            lengths.push(length(from, curve));
            from = curve[2];
        }
        lengths
    }

    /// The part between two distances from the start.
    fn part(&self, lengths: &[f32], from: f32, to: f32) -> Option<Self> {
        let mut part: Option<Self> = None;
        let (mut start, mut passed) = (self.start, 0.0);
        for (curve, length) in self.curves.iter().zip(lengths) {
            let (first, last) = ((from - passed).max(0.0), (to - passed).min(*length));
            if last > first {
                let shares = (at(start, curve, first), at(start, curve, last));
                let (cut_start, cut) = between(start, curve, shares);
                part.get_or_insert_with(|| Self {
                    start: cut_start,
                    ..Self::default()
                })
                .curves
                .push(cut);
            }
            passed += length;
            start = curve[2];
        }
        part
    }
}

pub fn cut(lines: Vec<Line>, trim: Trim) -> Vec<Line> {
    if trim.to - trim.from >= 1.0 {
        return lines;
    }
    let lengths: Vec<Vec<f32>> = lines.iter().map(Line::lengths).collect();
    let all: f32 = lengths.iter().flatten().sum();
    let mut cut = Vec::new();
    let mut passed = 0.0;
    for (line, lengths) in lines.iter().zip(&lengths) {
        let own: f32 = lengths.iter().sum();
        let (whole, before) = if trim.is_together {
            (own, 0.0)
        } else {
            (all, passed)
        };
        passed += own;
        let place = |share: f32| share * whole - before;
        let first = line.part(lengths, place(trim.from), place(trim.to));
        let second = line.part(lengths, place(trim.from - 1.0), place(trim.to - 1.0));
        match (first, second) {
            // Over the point where a closed line starts, it goes on.
            (Some(mut first), Some(second)) if line.is_closed && first.end() == second.start => {
                first.curves.extend(second.curves);
                cut.push(first);
            }
            (first, second) => cut.extend(first.into_iter().chain(second)),
        }
    }
    cut
}

fn mix(a: Point, b: Point, share: f32) -> Point {
    (a.0 + (b.0 - a.0) * share, a.1 + (b.1 - a.1) * share)
}

/// The curve up to `share` of it, and the rest.
fn split(start: Point, [a, b, end]: &[Point; 3], share: f32) -> ([Point; 3], [Point; 3]) {
    let (first, middle, last) = (
        mix(start, *a, share),
        mix(*a, *b, share),
        mix(*b, *end, share),
    );
    let (left, right) = (mix(first, middle, share), mix(middle, last, share));
    let point = mix(left, right, share);
    ([first, left, point], [right, last, *end])
}

fn between(start: Point, curve: &[Point; 3], (from, to): (f32, f32)) -> (Point, [Point; 3]) {
    let (head, _) = if to < 1.0 {
        split(start, curve, to)
    } else {
        (*curve, *curve)
    };
    if from <= 0.0 {
        return (start, head);
    }
    let (skipped, rest) = split(start, &head, from / to);
    (skipped[2], rest)
}

/// The points that a curve is measured by, after its start.
fn points(start: Point, curve: &[Point; 3]) -> impl Iterator<Item = Point> {
    (1..=PIECES).map(move |piece| split(start, curve, piece as f32 / PIECES as f32).0[2])
}

fn distance(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn length(start: Point, curve: &[Point; 3]) -> f32 {
    let mut from = start;
    points(start, curve)
        .map(|to| distance(std::mem::replace(&mut from, to), to))
        .sum()
}

/// How far along the curve `wanted` of its length is.
fn at(start: Point, curve: &[Point; 3], wanted: f32) -> f32 {
    let (mut from, mut passed) = (start, 0.0);
    for (index, to) in points(start, curve).enumerate() {
        let step = distance(from, to);
        if passed + step >= wanted && step > 0.0 {
            return (index as f32 + (wanted - passed) / step) / PIECES as f32;
        }
        passed += step;
        from = to;
    }
    1.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Line {
        let mut line = Line::default();
        for corner in [(10.0, 0.0), (10.0, 10.0), (0.0, 10.0), (0.0, 0.0)] {
            line.line_to(corner);
        }
        line.is_closed = true;
        line
    }

    fn is_near(a: Point, b: Point) -> bool {
        distance(a, b) < 0.01
    }

    #[test]
    fn a_part_of_a_line_is_cut_out() {
        let dashes = [MARK + 5.0, 25.0, 62.5, 1.0, 3.0];
        let marks = read(&dashes, 0.0);
        assert!(marks.is_behind);
        assert_eq!(marks.dashes, [3.0]);
        let cut = cut(vec![square()], marks.trim.unwrap());
        assert_eq!(cut.len(), 1);
        assert!(is_near(cut[0].start, (10.0, 0.0)));
        assert!(is_near(cut[0].end(), (5.0, 10.0)));
    }

    #[test]
    fn a_turned_part_goes_over_the_start() {
        let marks = read(&[MARK + 1.0, 0.0, 50.0, 1.0], -90.0);
        let cut = cut(vec![square()], marks.trim.unwrap());
        assert_eq!(cut.len(), 1);
        assert!(is_near(cut[0].start, (0.0, 10.0)));
        assert!(is_near(cut[0].end(), (10.0, 0.0)));
    }

    #[test]
    fn lines_can_be_cut_one_after_the_other() {
        let marks = read(&[MARK + 3.0, 0.0, 50.0, 1.0], 0.0);
        let cut = cut(vec![square(), square()], marks.trim.unwrap());
        assert_eq!(cut.len(), 1);
        assert!(is_near(cut[0].end(), (0.0, 0.0)));
    }

    #[test]
    fn plain_dashes_stay() {
        let marks = read(&[5.0, 2.0], 1.0);
        assert_eq!((marks.dashes, marks.offset), (&[5.0, 2.0][..], 1.0));
        assert_eq!((marks.trim, marks.is_behind), (None, false));
    }

    #[test]
    fn a_trim_reaches_the_lines_of_groups_before_it() {
        let file = json!({"layers": [{"shapes": [
            {"ty": "gr", "it": [{"ty": "sh"}, {"ty": "st"}]},
            {"ty": "tm", "s": {"k": 10}, "e": {"k": 20}, "o": {"k": 30}},
            {"ty": "gr", "it": [{"ty": "sh"}, {"ty": "st"}]},
            {"ty": "gr", "it": [{"ty": "sh"}, {"ty": "fl"}, {"ty": "st"}]},
        ]}]});
        let marked = mark(file.to_string().as_bytes()).unwrap();
        let marked: Value = serde_json::from_slice(&marked).unwrap();
        let shapes = &marked["layers"][0]["shapes"];
        assert_eq!(shapes[0]["it"][1]["d"][1]["v"]["k"], 10);
        assert_eq!(shapes[0]["it"][1]["d"][4]["n"], "o");
        assert!(shapes[2]["it"][1].get("d").is_none());
        // This one is behind its filling.
        assert_eq!(shapes[3]["it"][2]["d"][0]["v"]["k"], MARK + 4.0);
    }
}
