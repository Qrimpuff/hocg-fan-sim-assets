//! The codes that a small neural network compares cards in photos with, in their own file next to
//! `hocg_cards.json`: apps that read photos with this network need one for each card, a new card
//! doesn't need another training.
//!
//! The file is a list of records of [`RECORD`] bytes, without a header:
//! - the key of the `img_hash` of an illustration (8 bytes, see [`key`]), to look it up;
//! - its code ([`CODE`] bytes).
//!
//! They are sorted by card number, then by key, like the records of [`crate::recognition`].

use std::collections::HashMap;

pub use crate::recognition::key;

/// The name of the file. Codes only go with the network they were made for: another training needs
/// another version in the name, and this one stays published for the apps already released.
pub const FILE_NAME: &str = "hocg_card_codes_v1.bin";

/// Size of a code in bytes: 32 bits for each of the 8 x 11 parts of a card, row by row.
pub const CODE: usize = 8 * 11 * 32 / 8;

/// Size of a record in bytes.
pub const RECORD: usize = 8 + CODE;

/// What the parts of a card look like (the first bit is the lowest one of the first byte).
pub type CardCode = [u8; CODE];

/// The bytes of the file, from the card number, the `img_hash` and the code of each illustration.
/// When some have the same `img_hash` (e.g. a card and its foil), the last one is kept: other than
/// that, their order doesn't matter.
pub fn to_bytes<'a>(
    illustrations: impl IntoIterator<Item = (&'a str, &'a str, CardCode)>,
) -> Vec<u8> {
    let mut records = HashMap::new();
    for (card_number, img_hash, code) in illustrations {
        records.insert(key(img_hash), (card_number, code));
    }
    let mut records: Vec<_> = records.into_iter().collect();
    records.sort_by_key(|&(key, (card_number, _))| (card_number, key));
    let mut bytes = Vec::with_capacity(records.len() * RECORD);
    for (key, (_, code)) in records {
        bytes.extend(key.to_le_bytes());
        bytes.extend(code);
    }
    bytes
}

/// The codes of the illustrations, read from the file.
#[derive(Debug, Clone, Default)]
pub struct CardCodes(HashMap<u64, CardCode>);

impl CardCodes {
    /// Reads the bytes of the file, `None` if they are not whole records.
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let (records, rest) = bytes.as_chunks::<RECORD>();
        if !rest.is_empty() {
            return None;
        }
        let records = records.iter().map(|record| {
            let (key, code) = record.split_first_chunk::<8>()?;
            Some((u64::from_le_bytes(*key), code.try_into().ok()?))
        });
        Some(Self(records.collect::<Option<_>>()?))
    }

    /// The code of the illustration with this `img_hash`.
    pub fn get(&self, img_hash: &str) -> Option<&CardCode> {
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

    #[test]
    fn files_round_trip() {
        let bytes = to_bytes([("hBP01-001", "a", [1; CODE]), ("hBP01-002", "b", [2; CODE])]);
        assert_eq!(bytes.len(), 2 * RECORD);
        let codes = CardCodes::parse(&bytes).unwrap();
        assert_eq!(codes.len(), 2);
        assert_eq!(codes.get("a"), Some(&[1; CODE]));
        assert_eq!(codes.get("b"), Some(&[2; CODE]));
        assert_eq!(codes.get("c"), None);
        assert!(CardCodes::parse(&bytes[1..]).is_none());
        assert!(CardCodes::parse(&[]).unwrap().is_empty());
    }

    #[test]
    fn the_file_does_not_depend_on_the_order_of_the_illustrations() {
        let mut illustrations = vec![
            ("hBP02-001", "d", [4; CODE]),
            ("hBP01-001", "a", [1; CODE]),
            ("hBP01-001", "b", [2; CODE]),
        ];
        let bytes = to_bytes(illustrations.iter().copied());
        illustrations.reverse();
        assert_eq!(to_bytes(illustrations.iter().copied()), bytes);
        // sorted by card number
        assert_eq!(bytes[2 * RECORD..][..8], key("d").to_le_bytes());
        // the last one with an image hash is kept
        illustrations.push(("hBP01-001", "b", [3; CODE]));
        let codes = CardCodes::parse(&to_bytes(illustrations)).unwrap();
        assert_eq!((codes.len(), codes.get("b")), (3, Some(&[3; CODE])));
    }
}
