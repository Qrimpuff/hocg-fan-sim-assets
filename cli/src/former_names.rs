//! The former English names of the cards: the fan translations that players still use after the
//! official English name replaced them ("Mane-chan", now "Manager-chan").
//!
//! The name of a card changes in several places: Deck Log and the official site when the card is
//! printed in English, but most often @ogbajoj's sheet, which takes the official name as soon as it
//! is announced. So the names are compared once, before and after all the imports, see
//! [`SavedNames`].
//!
//! `former_names.json` has the names replaced before they were kept (April 2025 to December 2026),
//! found in the history of `hocg_cards.json` and checked by hand. It is applied on every run, so
//! these names don't depend on the published file. It also lists the `mistakes`: names that a card
//! had by error, never kept.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

use hocg_fan_sim_assets_model::{Card, CardType, CardsDatabase};
use serde::Deserialize;

use crate::{products::comparable_name, utils::clean_name};

#[derive(Deserialize)]
struct KnownNames {
    /// The old names by card number, from the oldest.
    former_names: BTreeMap<String, Vec<String>>,
    /// The names that were never the ones of the card, by card number.
    mistakes: BTreeMap<String, Vec<String>>,
}

static KNOWN_NAMES: LazyLock<KnownNames> =
    LazyLock::new(|| serde_json::from_str(include_str!("former_names.json")).unwrap());

/// The names of the saved cards, before a run changes them.
#[derive(Default)]
pub struct SavedNames {
    /// The former names of the cards.
    former: BTreeMap<String, Vec<String>>,
    /// The English names of the cards that are not printed in English: fan translations, or
    /// official names that are already announced.
    unofficial: BTreeMap<String, String>,
}

impl SavedNames {
    pub fn new(cards: &CardsDatabase) -> Self {
        let mut names = Self::default();
        for (number, card) in cards {
            if let Some(former) = &card.former_names.english {
                names.former.insert(number.clone(), former.clone());
            }
            // the cheers are named by their color, the rest was read by error
            if card.card_type != CardType::Cheer
                && !is_printed_in_english(card)
                && let Some(name) = &card.name.english
            {
                names.unofficial.insert(number.clone(), name.clone());
            }
        }
        names
    }

    /// Sets the former names of the cards, once their names are up to date: the ones of
    /// `former_names.json`, the saved ones, then the saved name if it was replaced during the run.
    /// Returns the number of names that were replaced.
    pub fn keep_former_names(&self, all_cards: &mut CardsDatabase) -> usize {
        let current: BTreeMap<String, String> = all_cards
            .iter()
            .filter_map(|(number, card)| {
                Some((number.clone(), comparable(card.name.english.as_deref()?)))
            })
            .collect();

        let mut replaced_count = 0;
        for (number, card) in all_cards {
            let Some(name) = current.get(number) else {
                // no name for now: what is known stays as it is
                card.former_names.english = self.former.get(number).cloned();
                continue;
            };
            let replaced = self.unofficial.get(number).filter(|old| {
                let old = comparable(old);
                // the name of another card was on this one by error
                old != *name
                    && !current
                        .iter()
                        .any(|(n, other)| n != number && *other == old)
            });

            let mut seen: BTreeSet<String> = KNOWN_NAMES
                .mistakes
                .get(number)
                .into_iter()
                .flatten()
                .map(|mistake| comparable(mistake))
                .collect();
            // the differences of case, spaces and punctuation are not another name
            seen.insert(name.clone());
            let mut keep = |old: &&String| is_english(old) && seen.insert(comparable(old));

            let mut former: Vec<String> = [&KNOWN_NAMES.former_names, &self.former]
                .into_iter()
                .filter_map(|names| names.get(number))
                .flatten()
                .filter(&mut keep)
                .cloned()
                .collect();
            if let Some(old) = replaced.filter(&mut keep) {
                println!(
                    "Former name of {number}: {old:?}, now {:?}",
                    card.name.english.as_deref().unwrap_or_default()
                );
                former.push(old.clone());
                replaced_count += 1;
            }
            card.former_names.english = Some(former).filter(|names| !names.is_empty());
        }
        replaced_count
    }
}

fn is_printed_in_english(card: &Card) -> bool {
    card.illustrations
        .iter()
        .any(|illust| illust.manage_id.english.is_some())
}

fn comparable(name: &str) -> String {
    comparable_name(&clean_name(name))
}

/// Whether it's a name in English: the sheet only has the Japanese name of a card that is not
/// translated yet.
fn is_english(name: &str) -> bool {
    !comparable(name).is_empty()
        && !name
            .chars()
            .any(|c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{4e00}'..='\u{9fff}'))
}

#[cfg(test)]
mod tests {
    use hocg_fan_sim_assets_model::{CardIllustration, Localized, SupportType};

    use super::*;

    /// A support card, printed in English or not. The numbers are not the ones of real cards, so
    /// that `former_names.json` doesn't have them.
    fn card(number: &str, name: &str, printed: bool) -> (String, Card) {
        (
            number.into(),
            Card {
                card_number: number.into(),
                name: Localized::both("マネちゃん".into(), name.into()),
                card_type: CardType::Support(SupportType::Staff),
                illustrations: vec![CardIllustration {
                    manage_id: if printed {
                        Localized::both([1].into(), [2].into())
                    } else {
                        Localized::jp([1].into())
                    },
                    ..Default::default()
                }],
                ..Default::default()
            },
        )
    }

    fn former(cards: &CardsDatabase, number: &str) -> Vec<String> {
        cards[number]
            .former_names
            .english
            .clone()
            .unwrap_or_default()
    }

    /// The former names of a card after a run that changes its name.
    fn renamed(old: (&str, bool), new: (&str, bool)) -> Vec<String> {
        let saved = SavedNames::new(&[card("hXX01-001", old.0, old.1)].into());
        let mut cards = [card("hXX01-001", new.0, new.1)].into();
        saved.keep_former_names(&mut cards);
        former(&cards, "hXX01-001")
    }

    #[test]
    fn keeps_the_replaced_fan_names() {
        // by the official sources
        assert_eq!(
            renamed(("Miofa", false), ("Mio-fam", true)),
            ["Miofa".to_owned()]
        );
        // by the sheet, before the card is printed in English
        assert_eq!(
            renamed(("Buhii!", false), ("Oink!", false)),
            ["Buhii!".to_owned()]
        );
        // the official sources don't always agree: not a fan name
        assert!(renamed(("holoX", true), ("Secret Society holoX", true)).is_empty());
    }

    #[test]
    fn ignores_what_is_not_another_name() {
        // only formatting
        assert!(renamed(("Mikkorone24", false), ("Mikkorone 24", true)).is_empty());
        assert!(renamed(("Gen ３", false), ("gen 3", true)).is_empty());
        // not translated yet
        assert!(renamed(("マネちゃん", false), ("Manager-chan", false)).is_empty());
        assert!(renamed(("", false), ("Manager-chan", false)).is_empty());

        // the name of another card, by error
        let saved = SavedNames::new(&[card("hXX01-001", "Doom", false)].into());
        let mut cards = [
            card("hXX01-001", "Hamburg Steak", false),
            card("hXX01-002", "Doom", false),
        ]
        .into();
        assert_eq!(saved.keep_former_names(&mut cards), 0);
        assert!(former(&cards, "hXX01-001").is_empty());

        // a cheer
        let mut cheer = card("hXX01-001", "White Cheer (Koyori SY", false);
        cheer.1.card_type = CardType::Cheer;
        let saved = SavedNames::new(&[cheer.clone()].into());
        cheer.1.name.english = Some("White Cheer".into());
        let mut cards = [cheer].into();
        assert_eq!(saved.keep_former_names(&mut cards), 0);
    }

    #[test]
    fn former_names_add_up_and_survive_a_clean_run() {
        let mut cards: CardsDatabase = [card("hXX01-001", "Mane-chan", false)].into();
        for (name, count) in [
            ("Mgr-chan", 1),
            ("Mgr-chan", 0),
            ("Manager-chan", 1),
            ("Manager-chan", 0),
        ] {
            // what a clean run does: the cards are made again, without their former names
            let saved = SavedNames::new(&cards);
            cards = [card("hXX01-001", name, false)].into();
            assert_eq!(saved.keep_former_names(&mut cards), count, "{name}");
        }
        assert_eq!(former(&cards, "hXX01-001"), ["Mane-chan", "Mgr-chan"]);

        // back to an old name: it's not a former name anymore
        let saved = SavedNames::new(&cards);
        cards = [card("hXX01-001", "Mane-chan", false)].into();
        saved.keep_former_names(&mut cards);
        assert_eq!(former(&cards, "hXX01-001"), ["Mgr-chan", "Manager-chan"]);

        // the name is missing for a run
        let saved = SavedNames::new(&cards);
        cards.get_mut("hXX01-001").unwrap().name.english = None;
        saved.keep_former_names(&mut cards);
        assert_eq!(former(&cards, "hXX01-001"), ["Mgr-chan", "Manager-chan"]);
    }

    #[test]
    fn past_names_are_always_there() {
        let mut cards: CardsDatabase = [
            card("hSD01-017", "Manager-chan", true),
            card("hBP06-093", "Yamada Lui the 54th", false),
            card("hBP08-097", "Rich Chocolat's Hamburg Steak", false),
        ]
        .into();
        assert_eq!(SavedNames::default().keep_former_names(&mut cards), 0);
        assert_eq!(former(&cards, "hSD01-017"), ["Mane-chan"]);
        assert_eq!(
            former(&cards, "hBP06-093"),
            ["YamadaLui54Sen", "YamadaLui54Sei"]
        );

        // a mistake is removed, even if it was saved
        cards.get_mut("hBP08-097").unwrap().former_names = Localized::en(vec!["Doom".into()]);
        let saved = SavedNames::new(&cards);
        saved.keep_former_names(&mut cards);
        assert!(former(&cards, "hBP08-097").is_empty());
    }

    #[test]
    fn known_names_are_not_mistakes_or_repeated() {
        for (number, names) in &KNOWN_NAMES.former_names {
            let comparables: BTreeSet<String> = names.iter().map(|n| comparable(n)).collect();
            assert_eq!(comparables.len(), names.len(), "{number}");
            assert!(names.iter().all(|name| is_english(name)), "{number}");
            assert!(!KNOWN_NAMES.mistakes.contains_key(number), "{number}");
        }
    }
}
