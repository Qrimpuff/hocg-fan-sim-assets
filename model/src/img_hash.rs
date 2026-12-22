//! Reading of the image hashes stored in the card database.
//!
//! Hashes are computed by the assets CLI (`hocg-fan-sim-assets-cli`), which also decides
//! which illustrations show the same artwork. This crate only needs to compare a hash with
//! the stored ones, to find an illustration from a [`crate::CardReference`] that was made
//! from an image hash, or a card in a picture.
//!
//! A hash looks like `v3|H32=..|CYM=..|..`. Only these components are read here:
//! - `H32`: 32x32 double-gradient perceptual hash of the whole card.
//! - `CYM`: average color of the whole card.
//!
//! Other components are ignored, so hashes from v2 onward can be compared.

use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};

const KEY_HASH: &str = "H32";
const KEY_COLOR: &str = "CYM";

const HASH_BITS: f32 = (32 * 32) as f32;
const WEIGHT_HASH: f32 = 0.925;
const WEIGHT_COLOR: f32 = 0.30;
/// Longest perceptual hash read, in 64-bit words: a 32x32 double gradient (v2 and v3) has 544
/// bits.
const MAX_WORDS: usize = 9;

/// The compared parts of an image hash, read once to be compared many times (see
/// [`ImgHash::dist`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImgHash {
    bits: [u64; MAX_WORDS],
    color: Option<[u8; 3]>,
}

impl ImgHash {
    /// An image hash of a perceptual hash (its bytes, as in `H32`) and an average color, e.g. of
    /// a card in a picture, to compare with the stored ones. `None` if the perceptual hash is
    /// longer than any stored one.
    pub fn new(hash: &[u8], color: Option<[u8; 3]>) -> Option<Self> {
        if hash.len() > MAX_WORDS * 8 {
            return None;
        }
        let mut bits = [0; MAX_WORDS];
        for (i, b) in hash.iter().enumerate() {
            bits[i / 8] |= (*b as u64) << (i % 8 * 8);
        }
        Some(Self { bits, color })
    }

    /// Reads an image hash, `None` if its perceptual hash cannot be read.
    pub fn parse(s: &str) -> Option<Self> {
        let mut bits = None;
        let mut color = None;
        // the first part is the version
        for part in s.split('|').skip(1) {
            let (key, value) = part.split_once('=')?;
            match key {
                KEY_HASH => bits = Some(STANDARD_NO_PAD.decode(value).ok()?),
                KEY_COLOR if value.len() == 6 => {
                    let byte = |i: usize| u8::from_str_radix(value.get(i..i + 2)?, 16).ok();
                    color = Some([byte(0)?, byte(2)?, byte(4)?]);
                }
                _ => {}
            }
        }
        Self::new(&bits?, color)
    }

    /// Distance between two image hashes, mostly from 0 (identical) to 1000, from the
    /// perceptual hash and the average color. These are computed and weighted the same way
    /// as in v2, so v2 hashes can still be compared.
    #[inline]
    pub fn dist(&self, other: &Self) -> u64 {
        let bits: u32 = self
            .bits
            .iter()
            .zip(&other.bits)
            .map(|(a, b)| (a ^ b).count_ones())
            .sum();
        let mut score = bits as f32 / HASH_BITS * WEIGHT_HASH;
        if let (Some(x), Some(y)) = (self.color, other.color) {
            let d = x
                .iter()
                .zip(y)
                .map(|(x, y)| (*x as f32 - y as f32).powi(2))
                .sum::<f32>()
                .sqrt()
                / (3.0f32 * 255.0 * 255.0).sqrt();
            score += d * WEIGHT_COLOR;
        }
        (score * 1000.0) as u64
    }
}

/// Distance between two image hashes (see [`ImgHash::dist`]). Hashes whose perceptual hash
/// cannot be read are at the maximum distance (1000).
pub fn dist_hash(h1: &str, h2: &str) -> u64 {
    match (ImgHash::parse(h1), ImgHash::parse(h2)) {
        (Some(a), Some(b)) => a.dist(&b),
        _ => 1000,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(bytes: &[u8], color: &str) -> String {
        format!("v3|H32={}|CYM={color}|L=JP", STANDARD_NO_PAD.encode(bytes))
    }

    #[test]
    fn distances() {
        let a = hash(&[0; 68], "000000");
        assert_eq!(dist_hash(&a, &a), 0);
        // 68 different bits
        let b = hash(&[1; 68], "000000");
        assert_eq!(dist_hash(&a, &b), (68.0 / 1024.0 * 0.925 * 1000.0) as u64);
        // only the color
        let c = hash(&[0; 68], "FFFFFF");
        assert_eq!(dist_hash(&a, &c), 300);
        // without a perceptual hash
        assert_eq!(dist_hash(&a, "v3|CYM=000000"), 1000);
        assert_eq!(dist_hash(&a, "v3|H32=!!|CYM=000000"), 1000);
        // without a color
        assert_eq!(
            dist_hash(&a, &format!("v3|H32={}", STANDARD_NO_PAD.encode([0; 68]))),
            0
        );
    }
}
