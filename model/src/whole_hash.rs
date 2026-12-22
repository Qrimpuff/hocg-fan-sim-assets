//! Hashes of whole card images, to recognize foil cards in photos.
//!
//! A foil adds its own light over a card: it drowns the colors and the shades compared by the
//! image hash ([`crate::img_hash`]), and much of the artwork for the coarser
//! [`crate::art_hash`]. This hash is of the undirected edge orientations (4 bins over 0..180
//! degrees) in a finer 12 x 16 grid over the whole card, normalized for local contrast: 1 bit per
//! bin, set for the half of the bins with the strongest edges. There are enough cells left that
//! are like the illustration to tell it from the others.
//!
//! It only uses exact arithmetic operations (no `ln` or `atan2`, which depend on the platform):
//! the hash of an image is the same everywhere.

/// Grid of orientation cells across the card.
pub const CELLS: (usize, usize) = (12, 16);
/// Undirected orientation bins (0, 45, 90, 135 degrees).
pub const ORIENTATIONS: usize = 4;
/// The part of a card the grid is on: left, top, width, height, in fractions of the card (not its
/// border, often off a bit in photos).
pub const WINDOW: [f32; 4] = [0.04, 0.04, 0.92, 0.92];
/// Samples per cell on each side.
const CELL_PX: usize = 6;
/// The light samples of the card (72 x 96).
const COLS: usize = CELLS.0 * CELL_PX;
const ROWS: usize = CELLS.1 * CELL_PX;
/// Dimensions of the descriptor (12 * 16 * 4 = 768 = 12 * 64 bits).
const DIMS: usize = CELLS.0 * CELLS.1 * ORIENTATIONS;
pub const WORDS: usize = DIMS / 64;
/// Size of a hash in bytes.
pub const BYTES: usize = WORDS * 8;

/// The hash of a whole card: a bit for each orientation of each cell, the cells row by row, from
/// the lowest bit of the first word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WholeHash(pub [u64; WORDS]);

impl WholeHash {
    /// A hash from its bytes (see [`Self::to_bytes`]), `None` if there are not [`BYTES`].
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != BYTES {
            return None;
        }
        let words = bytes.as_chunks::<8>().0;
        Some(Self(std::array::from_fn(|i| u64::from_le_bytes(words[i]))))
    }

    /// The bytes of the hash, as little-endian words.
    pub fn to_bytes(&self) -> [u8; BYTES] {
        let mut bytes = [0; BYTES];
        for (chunk, word) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(self.0) {
            *chunk = word.to_le_bytes();
        }
        bytes
    }

    /// How many bits are different, from 0 (identical) to 768 (opposite): 384 is unrelated.
    #[inline]
    pub fn dist(&self, other: &Self) -> u32 {
        (self.0.iter().zip(&other.0))
            .map(|(a, b)| (a ^ b).count_ones())
            .sum()
    }

    /// The hash of a card image (RGB pixels, row by row).
    pub fn of_image(width: usize, height: usize, rgb: &[u8]) -> Self {
        // (a foil multiplies the light of the card more than it adds to it)
        let light: Vec<f32> = (light(width, height, rgb).iter())
            .map(|light| logarithm(light + 8.0))
            .collect();
        let mut cells = [[0.0f32; ORIENTATIONS]; CELLS.0 * CELLS.1];
        for y in 1..ROWS - 1 {
            for x in 1..COLS - 1 {
                let at = y * COLS + x;
                let right = light[at + 1] - light[at - 1];
                let down = light[at + COLS] - light[at - COLS];
                let (bin, next) = orientation(right, down);
                let gradient = (right * right + down * down).sqrt();
                // between the two closest bins
                let cell = &mut cells[y / CELL_PX * CELLS.0 + x / CELL_PX];
                cell[bin % ORIENTATIONS] += (1.0 - next) * gradient;
                cell[(bin + 1) % ORIENTATIONS] += next * gradient;
            }
        }
        // the cells count about the same, without the flat ones
        let norms = cells.map(|cell| cell.iter().map(|v| v * v).sum::<f32>().sqrt());
        let usual = norms.iter().sum::<f32>() / norms.len() as f32;
        for (cell, norm) in cells.iter_mut().zip(norms) {
            for v in cell {
                *v /= norm + 0.5 * usual + 1e-6;
            }
        }
        let values = cells.as_flattened();
        let mut sorted = values.to_vec();
        let (_, &mut half, _) = sorted.select_nth_unstable_by(DIMS / 2, f32::total_cmp);
        let mut words = [0; WORDS];
        for (word, values) in words.iter_mut().zip(values.as_chunks::<64>().0) {
            for (i, v) in values.iter().enumerate() {
                *word |= u64::from(*v >= half) << i;
            }
        }
        Self(words)
    }
}

/// The bin of the undirected orientation of a gradient, and how much of it is in the next bin.
/// (The arc tangent is a polynomial, off by 1e-5 radians at most.)
fn orientation(right: f32, down: f32) -> (usize, f32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (ax, ay) = (right.abs(), down.abs());
    let is_steep = ay > ax;
    let (most, least) = if is_steep { (ay, ax) } else { (ax, ay) };
    let a = least / (most + 1e-30);
    let s = a * a;
    let angle = ((-0.046_496_475 * s + 0.159_314_22) * s - 0.327_622_76) * s * a + a;
    let angle = if is_steep { FRAC_PI_2 - angle } else { angle };
    let angle = if right * down < 0.0 {
        PI - angle
    } else {
        angle
    };
    let bin = angle * (ORIENTATIONS as f32 / PI);
    (bin as usize, bin - bin.floor())
}

/// The natural logarithm of a positive number (off by 1e-6 at most).
fn logarithm(v: f32) -> f32 {
    // (with the rest from 0.7 to 1.4)
    let bits = v.to_bits().wrapping_sub(0x3f35_04f3);
    let exponent = (bits as i32 >> 23) as f32;
    let rest = f32::from_bits((bits & 0x007f_ffff) + 0x3f35_04f3);
    let t = (rest - 1.0) / (rest + 1.0);
    let s = t * t;
    let series = 2.0 * t * (1.0 + s * (1.0 / 3.0 + s * (0.2 + s * (1.0 / 7.0 + s / 9.0))));
    exponent * std::f32::consts::LN_2 + series
}

/// The light samples of a card image over [`WINDOW`], row by row: each the average luma
/// (`0.299 r + 0.587 g + 0.114 b`) of its area (rounded to whole pixels, at least one).
fn light(width: usize, height: usize, rgb: &[u8]) -> Vec<f32> {
    if width == 0 || height == 0 || rgb.len() < width * height * 3 {
        return vec![0.0; COLS * ROWS];
    }
    // the pixels of a sample: from, to
    let spans = |size: usize, start: f32, part: f32, samples: usize| -> Vec<(usize, usize)> {
        let (side, limit) = (size as f32, size as f32);
        let len = side * part / samples as f32;
        let first = side * start - side / 2.0;
        (0..samples)
            .map(|i| {
                let at = side / 2.0 + (first + (i as f32 + 0.5) * len);
                let from = (at - len / 2.0 + 0.5).floor().clamp(0.0, limit - 1.0) as usize;
                let to = (at + len / 2.0 + 0.5).floor().clamp(0.0, limit) as usize;
                (from, to.max(from + 1))
            })
            .collect()
    };
    let columns = spans(width, WINDOW[0], WINDOW[2], COLS);
    let mut out = Vec::with_capacity(COLS * ROWS);
    for (y0, y1) in spans(height, WINDOW[1], WINDOW[3], ROWS) {
        for &(x0, x1) in &columns {
            // in thousandths
            let sum: u64 = (y0..y1)
                .flat_map(|y| {
                    rgb[(y * width + x0) * 3..(y * width + x1) * 3]
                        .as_chunks::<3>()
                        .0
                })
                .map(|&[r, g, b]| 299 * r as u64 + 587 * g as u64 + 114 * b as u64)
                .sum();
            out.push(sum as f32 / (((x1 - x0) * (y1 - y0)) as f32 * 1000.0));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A card image of blocks of pseudo-random shades, with a glare from a corner to the other.
    fn card(width: usize, height: usize, seed: usize, glare: f32) -> Vec<u8> {
        let mut rgb = Vec::with_capacity(width * height * 3);
        for y in 0..height {
            for x in 0..width {
                // (the same blocks at every size)
                let (bx, by) = (x * 21 / width, y * 29 / height);
                let v = ((bx * 7919 + by * 104729 + bx * by * seed * 31) % 251) as f32;
                let across = (x as f32 / width as f32 - y as f32 / height as f32).abs();
                let light = glare * 255.0 * (1.0 - across);
                let shade = |v: f32| (v * (1.0 - glare) + light) as u8;
                rgb.extend([shade(v), shade(v / 2.0), shade(255.0 - v)]);
            }
        }
        rgb
    }

    fn hash(width: usize, height: usize, seed: usize, glare: f32) -> WholeHash {
        WholeHash::of_image(width, height, &card(width, height, seed, glare))
    }

    #[test]
    fn bytes_round_trip() {
        let hash = hash(200, 280, 1, 0.0);
        assert_eq!(WholeHash::from_bytes(&hash.to_bytes()), Some(hash));
        assert_eq!(WholeHash::from_bytes(&[0; BYTES - 1]), None);
        // half of the bits are set
        assert_eq!(hash.dist(&WholeHash([0; WORDS])), DIMS as u32 / 2);
        assert_eq!(hash.dist(&WholeHash(hash.0.map(|w| !w))), DIMS as u32);
    }

    #[test]
    fn a_card_at_another_size_or_under_a_light_is_closer_than_another_card() {
        let own = hash(630, 880, 1, 0.0);
        let other = own.dist(&hash(630, 880, 2, 0.0));
        assert!(other > 250, "{other}");
        for (same, most) in [(hash(300, 420, 1, 0.0), 100), (hash(630, 880, 1, 0.6), 150)] {
            assert!(own.dist(&same) < most, "{}", own.dist(&same));
        }
    }

    #[test]
    fn images_without_pixels_are_hashed() {
        assert_eq!(
            WholeHash::of_image(0, 0, &[]),
            WholeHash::of_image(9, 9, &[])
        );
        WholeHash::of_image(1, 1, &[1, 2, 3]);
    }
}
