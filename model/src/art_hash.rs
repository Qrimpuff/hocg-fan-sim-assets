//! Hashes of the artwork of a card image, to recognize cards in photos (see
//! [`crate::CardIllustration::art_hash`]).
//!
//! In photos, cards are lit unevenly, glossy, worn or foiled, and their frames and texts look
//! alike from card to card: the image hash of the whole card ([`crate::img_hash`]) is not
//! always enough to tell them apart. Foil cards also darken or invert bright backgrounds under
//! camera lighting, which breaks hashes of the light.
//!
//! This hash is of the undirected edge orientations (4 bins over 0..180 degrees) in an 8 x 6
//! grid over the artwork, normalized for local contrast and quantized by quartile to 2 bits per
//! bin (`{-3, -1, +1, +3}`, as `2a + b` in two 192-bit masks). Undirected orientations stay the
//! same when foil inverts the background of a card, and the 8 x 6 grid tolerates small shifts
//! and turns.
//!
//! The light of the artwork is sampled in [`SAMPLES`] cells over [`WINDOW`] of the card (see
//! [`ArtHash::of_light`]): a reader of photos samples its own crops of cards the same way, and
//! compares them with the hashes of the illustrations ([`ArtHash::dist`]).

use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};

/// The version of the hash, the first part of its string.
const VERSION: &str = "v1";
const KEY_HASH: &str = "HOG";

/// The artwork of a card: left, top, width, height, in fractions of the card.
pub const WINDOW: [f32; 4] = [0.06, 0.10, 0.88, 0.52];
/// Grid of orientation cells across the artwork.
const CELLS_X: usize = 8;
const CELLS_Y: usize = 6;
/// Samples per cell on each side.
const CELL_PX: usize = 6;
/// The light samples of the artwork: columns, rows (48 x 36).
pub const SAMPLES: (usize, usize) = (CELLS_X * CELL_PX, CELLS_Y * CELL_PX);
/// Undirected orientation bins (0, 45, 90, 135 degrees).
const ORI: usize = 4;
/// Dimensions of the descriptor (8 * 6 * 4 = 192 = 3 * 64 bits).
const DIMS: usize = CELLS_X * CELLS_Y * ORI;
const WORDS: usize = DIMS / 64;
/// Size of a hash in bytes (the two masks: `a` then `b`).
pub const BYTES: usize = WORDS * 8 * 2;
/// The mean gradient of a cell with details (see [`Activity::active_cells`]).
const ACTIVE_CELL: f32 = 4.0;

/// The hash of an artwork.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ArtHash {
    a: [u64; WORDS],
    b: [u64; WORDS],
}

/// How much detail an artwork has: a flat area (e.g. a blank margin of a screenshot) has a
/// hash of its noise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Activity {
    /// cells of the grid with details, out of 48
    pub active_cells: usize,
    /// mean gradient of the cells
    pub mean_gradient: f32,
}

impl ArtHash {
    /// Reads a hash (`v1|HOG=..`). Hashes of other versions are not read.
    pub fn parse(s: &str) -> Option<Self> {
        let mut parts = s.split('|');
        if parts.next() != Some(VERSION) {
            return None;
        }
        let value = parts.find_map(|part| part.strip_prefix(KEY_HASH)?.strip_prefix('='))?;
        Self::from_bytes(&STANDARD_NO_PAD.decode(value).ok()?)
    }

    /// A hash from its bytes (see [`Self::to_bytes`]), `None` if there are not [`BYTES`].
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != BYTES {
            return None;
        }
        let word = |i: usize| u64::from_le_bytes(bytes[i * 8..][..8].try_into().unwrap());
        Some(Self {
            a: std::array::from_fn(word),
            b: std::array::from_fn(|i| word(WORDS + i)),
        })
    }

    /// The bytes of the hash: its two masks, as little-endian words.
    pub fn to_bytes(&self) -> [u8; BYTES] {
        let mut bytes = [0; BYTES];
        for (chunk, word) in bytes
            .as_chunks_mut::<8>()
            .0
            .iter_mut()
            .zip(self.a.iter().chain(&self.b))
        {
            chunk.copy_from_slice(&word.to_le_bytes());
        }
        bytes
    }

    /// Distance between two hashes, from 0 (identical) to 960 (opposite): 480 is unrelated.
    #[inline]
    pub fn dist(&self, other: &Self) -> u32 {
        let (mut aa, mut ab, mut ba, mut bb) = (0, 0, 0, 0);
        for k in 0..WORDS {
            aa += (self.a[k] ^ other.a[k]).count_ones();
            ab += (self.a[k] ^ other.b[k]).count_ones();
            ba += (self.b[k] ^ other.a[k]).count_ones();
            bb += (self.b[k] ^ other.b[k]).count_ones();
        }
        (4 * aa + 2 * (ab + ba) + bb).saturating_sub(2 * DIMS as u32)
    }

    /// The hash of the artwork of a card image (RGB pixels, row by row).
    pub fn of_image(width: usize, height: usize, rgb: &[u8]) -> Self {
        Self::of_light(&light(width, height, rgb)).0
    }

    /// The hash of an artwork from its light: [`SAMPLES`] cells, row by row, each the average
    /// luma (`0.299 r + 0.587 g + 0.114 b`) of its area of [`WINDOW`]. With how much detail the
    /// artwork has.
    pub fn of_light(light: &[f32]) -> (Self, Activity) {
        let (cols, rows) = SAMPLES;
        assert_eq!(light.len(), cols * rows, "{cols} x {rows} samples");
        let mut hist = [0f32; DIMS];
        let mut cell_gradient = [0f32; CELLS_X * CELLS_Y];
        let bins_per_radian = ORI as f32 / std::f32::consts::PI;
        for y in 0..rows {
            for x in 0..cols {
                let gx = if x > 0 && x + 1 < cols {
                    light[y * cols + x + 1] - light[y * cols + x - 1]
                } else {
                    0.0
                };
                let gy = if y > 0 && y + 1 < rows {
                    light[(y + 1) * cols + x] - light[(y - 1) * cols + x]
                } else {
                    0.0
                };
                let gradient = gx.hypot(gy);
                if gradient == 0.0 {
                    continue;
                }
                let cell = y / CELL_PX * CELLS_X + x / CELL_PX;
                cell_gradient[cell] += gradient;
                // the orientation, between the two closest bins
                let mut angle = gy.atan2(gx);
                if angle < 0.0 {
                    angle += std::f32::consts::PI;
                }
                let bin = angle * bins_per_radian;
                let b0 = (bin as usize) & (ORI - 1);
                let b1 = (b0 + 1) & (ORI - 1);
                let w1 = bin - bin.floor();
                hist[cell * ORI + b0] += (1.0 - w1) * gradient;
                hist[cell * ORI + b1] += w1 * gradient;
            }
        }
        let means = cell_gradient.map(|g| g * (1.0 / (CELL_PX * CELL_PX) as f32));
        let active_cells = means.iter().filter(|&&m| m >= ACTIVE_CELL).count();
        let mean_gradient = means.iter().sum::<f32>() / means.len() as f32;
        // soft local contrast normalization of the cells (glare and foil don't dominate)
        let norms: Vec<f32> = hist
            .chunks(ORI)
            .map(|c| (c.iter().map(|v| v * v).sum::<f32>() + 1e-4).sqrt())
            .collect();
        let global = norms.iter().sum::<f32>() / norms.len() as f32 * 0.5 + 1e-4;
        for (cell, norm) in hist.chunks_mut(ORI).zip(&norms) {
            let scale = 1.0 / (norm + global);
            for v in cell {
                *v *= scale;
            }
        }
        // 2 bits by quartile of rank: {-3, -1, +1, +3} = 2a + b
        let mut order: [usize; DIMS] = std::array::from_fn(|i| i);
        order.sort_unstable_by(|&i, &j| hist[i].total_cmp(&hist[j]));
        let mut hash = Self::default();
        let q = DIMS / 4;
        for (rank, &i) in order.iter().enumerate() {
            let (word, bit) = (i / 64, 1u64 << (i % 64));
            if rank >= 2 * q {
                hash.a[word] |= bit;
            }
            if (q..2 * q).contains(&rank) || rank >= 3 * q {
                hash.b[word] |= bit;
            }
        }
        let activity = Activity {
            active_cells,
            mean_gradient,
        };
        (hash, activity)
    }
}

impl std::fmt::Display for ArtHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let bytes = STANDARD_NO_PAD.encode(self.to_bytes());
        write!(f, "{VERSION}|{KEY_HASH}={bytes}")
    }
}

/// The light of the artwork of a card image: [`SAMPLES`] cells over [`WINDOW`], each the average
/// luma of the pixels of its area (rounded to whole pixels, at least one).
pub fn light(width: usize, height: usize, rgb: &[u8]) -> Vec<f32> {
    let (cols, rows) = SAMPLES;
    if width == 0 || height == 0 || rgb.len() < width * height * 3 {
        return vec![0.0; cols * rows];
    }
    let (w, h) = (width as f32, height as f32);
    let (cell_w, cell_h) = (w * WINDOW[2] / cols as f32, h * WINDOW[3] / rows as f32);
    // the pixels of a cell: from, to
    let span = |at: f32, len: f32, limit: usize| {
        let from = ((at - len / 2.0).round().max(0.0) as usize).min(limit - 1);
        let to = ((at + len / 2.0).round().max(0.0) as usize).clamp(from + 1, limit);
        (from, to)
    };
    let x_spans: Vec<_> = (0..cols)
        .map(|c| span(w * WINDOW[0] + (c as f32 + 0.5) * cell_w, cell_w, width))
        .collect();
    let mut out = Vec::with_capacity(cols * rows);
    for r in 0..rows {
        let (y0, y1) = span(h * WINDOW[1] + (r as f32 + 0.5) * cell_h, cell_h, height);
        for &(x0, x1) in &x_spans {
            let mut sum = [0u64; 3];
            for y in y0..y1 {
                for p in rgb[(y * width + x0) * 3..(y * width + x1) * 3]
                    .as_chunks::<3>()
                    .0
                {
                    for c in 0..3 {
                        sum[c] += p[c] as u64;
                    }
                }
            }
            let n = ((x1 - x0) * (y1 - y0)) as f32;
            let [r, g, b] = sum.map(|s| s as f32);
            out.push((r * 0.299 + g * 0.587 + b * 0.114) / n);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A card image of blocks of pseudo-random shades.
    fn card(width: usize, height: usize, invert: bool) -> Vec<u8> {
        let mut rgb = Vec::with_capacity(width * height * 3);
        for y in 0..height {
            for x in 0..width {
                // (the same blocks at every size)
                let (bx, by) = (x * 21 / width, y * 29 / height);
                let v = ((bx * 7919 + by * 104729) % 251) as u8;
                let p = [v, v / 2, 255 - v];
                rgb.extend(if invert { p.map(|c| 255 - c) } else { p });
            }
        }
        rgb
    }

    #[test]
    fn strings_round_trip() {
        let hash = ArtHash::of_image(200, 280, &card(200, 280, false));
        let s = hash.to_string();
        assert!(s.starts_with("v1|HOG="), "{s}");
        assert_eq!(ArtHash::parse(&s), Some(hash));
        assert_eq!(ArtHash::from_bytes(&hash.to_bytes()), Some(hash));
        assert_eq!(ArtHash::parse(&s.replace("v1", "v2")), None);
        assert_eq!(ArtHash::parse("v1|HOG=AAAA"), None);
        assert_eq!(ArtHash::parse(""), None);
    }

    #[test]
    fn distances() {
        let hash = ArtHash::of_image(200, 280, &card(200, 280, false));
        assert_eq!(hash.dist(&hash), 0);
        let opposite = ArtHash {
            a: hash.a.map(|w| !w),
            b: hash.b.map(|w| !w),
        };
        assert_eq!(hash.dist(&opposite), 960);
    }

    #[test]
    fn same_artwork_at_other_sizes_and_inverted() {
        let large = ArtHash::of_image(630, 880, &card(630, 880, false));
        let small = ArtHash::of_image(150, 210, &card(150, 210, false));
        let inverted = ArtHash::of_image(150, 210, &card(150, 210, true));
        assert!(large.dist(&small) < 90, "{}", large.dist(&small));
        assert!(small.dist(&inverted) < 20, "{}", small.dist(&inverted));
    }

    #[test]
    fn flat_artworks_have_no_activity() {
        let (_, activity) = ArtHash::of_light(&vec![128.0; SAMPLES.0 * SAMPLES.1]);
        assert_eq!(activity.active_cells, 0);
        let (_, activity) = ArtHash::of_light(&light(200, 280, &card(200, 280, false)));
        assert!(activity.active_cells > 24, "{activity:?}");
    }
}
