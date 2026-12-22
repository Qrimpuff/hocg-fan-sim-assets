//! The hashes to recognize cards in photos, in their own file next to `hocg_cards.json`: only
//! apps that read photos need them, and they don't compress.
//!
//! The file is a list of records of [`RECORD`] bytes, without a header:
//! - the key of the `img_hash` of an illustration (8 bytes, see [`key`]), to look it up;
//! - the hash of its artwork ([`ArtHash::to_bytes`], 48 bytes);
//! - the hash of its whole card ([`WholeHash::to_bytes`], 96 bytes).
//!
//! Records are looked up by image hash because it comes from the image: the order of the
//! illustrations of a card can change, and the path of an unreleased image can be reused. They
//! are sorted by card number, then by key, so the file only changes where the images did.

use std::collections::HashMap;

use crate::art_hash::{self, ArtHash};
use crate::whole_hash::{self, WholeHash};

/// The name of the file. A change to the hashes or to the records needs another version in the
/// name: apps already released read this one, so it stays published for them.
pub const FILE_NAME: &str = "hocg_recognition_v1.bin";

/// Size of a record in bytes.
pub const RECORD: usize = 8 + art_hash::BYTES + whole_hash::BYTES;

/// The hashes of the image of an illustration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecognitionHashes {
    pub art: ArtHash,
    pub whole: WholeHash,
}

impl RecognitionHashes {
    /// The hashes of a card image (RGB pixels, row by row).
    pub fn of_image(width: usize, height: usize, rgb: &[u8]) -> Self {
        Self {
            art: ArtHash::of_image(width, height, rgb),
            whole: WholeHash::of_image(width, height, rgb),
        }
    }
}

/// The key of an `img_hash` (FNV-1a).
pub fn key(img_hash: &str) -> u64 {
    img_hash.bytes().fold(0xcbf29ce484222325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100000001b3)
    })
}

/// The bytes of the file, from the card number, the `img_hash` and the hashes of each
/// illustration. When some have the same `img_hash` (e.g. a card and its foil), the last one is
/// kept: other than that, their order doesn't matter.
pub fn to_bytes<'a>(
    illustrations: impl IntoIterator<Item = (&'a str, &'a str, RecognitionHashes)>,
) -> Vec<u8> {
    let mut records = HashMap::new();
    for (card_number, img_hash, hashes) in illustrations {
        records.insert(key(img_hash), (card_number, hashes));
    }
    let mut records: Vec<_> = records.into_iter().collect();
    records.sort_by_key(|&(key, (card_number, _))| (card_number, key));
    let mut bytes = Vec::with_capacity(records.len() * RECORD);
    for (key, (_, hashes)) in records {
        bytes.extend(key.to_le_bytes());
        bytes.extend(hashes.art.to_bytes());
        bytes.extend(hashes.whole.to_bytes());
    }
    bytes
}

/// The hashes of the illustrations, read from the file.
#[derive(Debug, Clone, Default)]
pub struct RecognitionTable(HashMap<u64, RecognitionHashes>);

impl RecognitionTable {
    /// Reads the bytes of the file, `None` if they are not whole records.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let (records, rest) = bytes.as_chunks::<RECORD>();
        if !rest.is_empty() {
            return None;
        }
        let records = records.iter().map(|record| {
            let (key, hashes) = record.split_first_chunk::<8>()?;
            let (art, whole) = hashes.split_at(art_hash::BYTES);
            let hashes = RecognitionHashes {
                art: ArtHash::from_bytes(art)?,
                whole: WholeHash::from_bytes(whole)?,
            };
            Some((u64::from_le_bytes(*key), hashes))
        });
        Some(Self(records.collect::<Option<_>>()?))
    }

    /// The hashes of the illustration with this `img_hash`.
    pub fn get(&self, img_hash: &str) -> Option<&RecognitionHashes> {
        self.0.get(&key(img_hash))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hashes(seed: u8) -> RecognitionHashes {
        RecognitionHashes {
            art: ArtHash::from_bytes(&[seed; art_hash::BYTES]).unwrap(),
            whole: WholeHash::from_bytes(&[seed; whole_hash::BYTES]).unwrap(),
        }
    }

    #[test]
    fn files_round_trip() {
        let bytes = to_bytes([("hBP01-001", "a", hashes(1)), ("hBP01-002", "b", hashes(2))]);
        assert_eq!(bytes.len(), 2 * RECORD);
        let table = RecognitionTable::parse(&bytes).unwrap();
        assert_eq!(table.len(), 2);
        assert_eq!(table.get("a"), Some(&hashes(1)));
        assert_eq!(table.get("b"), Some(&hashes(2)));
        assert_eq!(table.get("c"), None);
        assert!(RecognitionTable::parse(&bytes[1..]).is_none());
        assert!(RecognitionTable::parse(&[]).unwrap().is_empty());
    }

    #[test]
    fn the_file_does_not_depend_on_the_order_of_the_illustrations() {
        let mut illustrations = vec![
            ("hBP02-001", "d", hashes(4)),
            ("hBP01-001", "a", hashes(1)),
            ("hBP01-001", "b", hashes(2)),
        ];
        let bytes = to_bytes(illustrations.iter().copied());
        illustrations.reverse();
        assert_eq!(to_bytes(illustrations.iter().copied()), bytes);
        assert_eq!(bytes.len(), 3 * RECORD);
        // sorted by card number
        assert_eq!(bytes[2 * RECORD..][..8], key("d").to_le_bytes());
        // the last one with an image hash is kept
        illustrations.push(("hBP01-001", "b", hashes(3)));
        let bytes = to_bytes(illustrations);
        assert_eq!(bytes.len(), 3 * RECORD);
        let table = RecognitionTable::parse(&bytes).unwrap();
        assert_eq!(table.get("b"), Some(&hashes(3)));
    }
}
