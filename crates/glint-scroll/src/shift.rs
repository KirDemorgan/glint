//! Finds how far the content moved between two captures of the same area.

use std::ops::Range;

/// Width in pixels of the row pieces that are compared.
const CELL: usize = 32;
const PARTS: usize = 4;
/// Channels may differ by this much and still be the same content, as after a font is redrawn.
const TOLERANCE: u8 = 2;
/// More changed pieces than this add time, not certainty.
const MAX_SAMPLES: usize = 4000;
const MIN_SAMPLES: usize = 24;
/// Share of the changed pieces that have to be found again at the new place.
const ACCEPTED: f64 = 0.6;
/// Scores this close are equally good, as in a list of identical rows.
const TIE: f64 = 0.02;

/// Average brightness along a piece of one pixel row.
type Signature = [u8; PARTS];

/// Brightness signatures of every row piece of one capture.
#[derive(Debug, Clone)]
pub(crate) struct Signatures {
    cells: Vec<Signature>,
    columns: usize,
}

impl Signatures {
    pub(crate) fn of(pixels: &[u8], width: usize) -> Self {
        let columns = (width / CELL).max(1);
        let cell = CELL.min(width);
        let part = (cell / PARTS).max(1);
        let cells = pixels
            .chunks_exact(width * 4)
            .flat_map(|row| {
                (0..columns).map(move |column| {
                    std::array::from_fn(|index| {
                        let start = (column * cell + index * part).min(width - 1);
                        let end = (start + part).min(width);
                        brightness(&row[start * 4..end * 4])
                    })
                })
            })
            .collect();
        Self { cells, columns }
    }

    fn at(&self, row: usize, column: usize) -> Signature {
        self.cells[row * self.columns + column]
    }
}

fn brightness(pixels: &[u8]) -> u8 {
    let pixels = pixels.as_chunks::<4>().0;
    let sum: usize = pixels
        .iter()
        .map(|&[b, g, r, _]| usize::from(b) + 2 * usize::from(g) + usize::from(r))
        .sum();
    (sum / (4 * pixels.len().max(1))) as u8
}

fn same(a: Signature, b: Signature) -> bool {
    a.iter().zip(b).all(|(&a, b)| a.abs_diff(b) <= TOLERANCE)
}

/// What happened between two captures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Motion {
    /// Nothing moved, though something small may blink or play.
    Still,
    /// The content went up by this many rows; negative when it went down.
    Shift(i32),
    Unknown,
}

/// How the content of `rows` moved between `before` and `after`. Among equally good answers, the
/// one nearest to `expected` wins.
pub(crate) fn find_motion(
    before: &Signatures,
    after: &Signatures,
    rows: Range<usize>,
    expected: Option<i32>,
) -> Motion {
    let columns = before.columns.min(after.columns);
    let mut textured = 0_usize;
    let mut changed = Vec::new();
    for row in 1..after.cells.len() / after.columns {
        for column in 0..columns {
            let now = after.at(row, column);
            if same(now, after.at(row - 1, column)) {
                continue;
            }
            textured += 1;
            if rows.contains(&row) && !same(now, before.at(row, column)) {
                changed.push((row, column));
            }
        }
    }
    let still = if changed.len() * 5 < textured {
        Motion::Still
    } else {
        Motion::Unknown
    };
    if changed.len() < MIN_SAMPLES {
        return still;
    }
    let step = changed.len().div_ceil(MAX_SAMPLES);
    let samples: Vec<_> = changed.into_iter().step_by(step).collect();
    let needed = (samples.len() / 20).max(MIN_SAMPLES);

    let height = rows.len() as i32;
    let farthest = height - (height / 12).max(16);
    let scores: Vec<(i32, f64)> = (-farthest..=farthest)
        .filter(|&shift| shift != 0)
        .filter_map(|shift| {
            let (mut found, mut total) = (0_usize, 0_usize);
            for &(row, column) in &samples {
                let Some(source) = row.checked_add_signed(shift as isize) else {
                    continue;
                };
                if source > 0 && rows.contains(&source) {
                    total += 1;
                    found += usize::from(
                        same(after.at(row, column), before.at(source, column))
                            && same(after.at(row - 1, column), before.at(source - 1, column)),
                    );
                }
            }
            (total >= needed).then_some((shift, found as f64 / total as f64))
        })
        .collect();
    let best = scores.iter().map(|&(_, score)| score).fold(0.0, f64::max);
    if best < ACCEPTED {
        return still;
    }
    scores
        .into_iter()
        .filter(|&(_, score)| score >= best - TIE)
        .min_by_key(|&(shift, _)| shift.abs_diff(expected.unwrap_or_default()))
        .map_or(still, |(shift, _)| Motion::Shift(shift))
}
