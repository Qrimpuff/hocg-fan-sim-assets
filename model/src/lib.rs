pub mod art_hash;
pub mod card_codes;
pub mod img_hash;
pub mod recognition;
pub mod whole_hash;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::ops::Deref;
use std::{cmp::Ordering, num::ParseIntError};

use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};

pub use crate::art_hash::ArtHash;
pub use crate::img_hash::{ImgHash, dist_hash};
pub use crate::whole_hash::WholeHash;
/// Previews of card images: see [`CardIllustration::img_placeholder`].
pub use hocg_fan_sim_assets_cardhash as cardhash;

pub type CardsDatabase = BTreeMap<String, Card>;

/// The products cards are released in, by expansion code (e.g. "hBP01", "hSD01", "hPR"). Stored
/// in its own file, `hocg_products.json`, next to `hocg_cards.json`.
pub type ProductsDatabase = BTreeMap<String, Product>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Japanese,
    English,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Localized<T: Eq + Serialize> {
    #[serde(skip_serializing_if = "is_default")]
    #[serde(rename = "jp")]
    pub japanese: Option<T>,
    #[serde(skip_serializing_if = "is_default")]
    #[serde(rename = "en")]
    pub english: Option<T>,
}

impl<T: Eq + Serialize> Localized<T> {
    pub fn new(language: Language, value: T) -> Self {
        match language {
            Language::Japanese => Localized::jp(value),
            Language::English => Localized::en(value),
        }
    }

    pub fn both(jp: T, en: T) -> Self {
        Self {
            japanese: Some(jp),
            english: Some(en),
        }
    }

    pub fn jp(jp: T) -> Self {
        Self {
            japanese: Some(jp),
            english: None,
        }
    }

    pub fn en(en: T) -> Self {
        Self {
            japanese: None,
            english: Some(en),
        }
    }

    pub fn value(&self, language: Language) -> &Option<T> {
        match language {
            Language::Japanese => &self.japanese,
            Language::English => &self.english,
        }
    }

    pub fn value_mut(&mut self, language: Language) -> &mut Option<T> {
        match language {
            Language::Japanese => &mut self.japanese,
            Language::English => &mut self.english,
        }
    }

    pub fn has_value(&self) -> bool {
        self.japanese.is_some() || self.english.is_some()
    }

    /// Serializes the `Localized` struct to a JSON object with both languages.
    fn full_serialize<S>(x: &Self, s: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut rgb = s.serialize_struct("Localized", 3)?;
        rgb.serialize_field("jp", &x.japanese)?;
        rgb.serialize_field("en", &x.english)?;
        rgb.end()
    }
}

impl<T: Eq + Serialize + Ord> PartialOrd for Localized<T> {
    fn partial_cmp(&self, other: &Localized<T>) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<T: Eq + Serialize + Ord> Ord for Localized<T> {
    fn cmp(&self, other: &Self) -> Ordering {
        // use Reverse to pull None at the end, while keeping original order for Some values
        (
            Reverse(self.japanese.as_ref().map(Reverse)),
            Reverse(self.english.as_ref().map(Reverse)),
        )
            .cmp(&(
                Reverse(other.japanese.as_ref().map(Reverse)),
                Reverse(other.english.as_ref().map(Reverse)),
            ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CardType {
    #[serde(rename = "oshi_holomem")]
    OshiHoloMember,
    #[serde(rename = "holomem")]
    HoloMember,
    Support(SupportType),
    Cheer,
    #[default]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupportType {
    Staff,
    Item,
    Event,
    Tool,
    Mascot,
    Fan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Color {
    White,
    Green,
    Red,
    Blue,
    Purple,
    Yellow,
    Colorless,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BloomLevel {
    Debut,
    First,
    Second,
    Spot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[serde(default)]
pub struct Card {
    pub card_number: String,
    #[serde(serialize_with = "Localized::full_serialize")]
    pub name: Localized<String>,
    /// Names the card had before, that players still use, from the oldest: the fan translations
    /// replaced by the official English name, e.g. ["Mane-chan"] for "Manager-chan". Not in
    /// [`Card::names`]: the texts of the cards don't refer to them.
    #[serde(skip_serializing_if = "is_default")]
    pub former_names: Localized<Vec<String>>,
    pub card_type: CardType,
    #[serde(skip_serializing_if = "is_default")]
    pub colors: Vec<Color>, // oshi, holomem
    #[serde(skip_serializing_if = "is_default")]
    pub life: u32, // oshi
    #[serde(skip_serializing_if = "is_default")]
    pub hp: u32, // holomem
    #[serde(skip_serializing_if = "is_default")]
    pub bloom_level: Option<BloomLevel>, // holomem
    #[serde(skip_serializing_if = "is_default")]
    pub buzz: bool, // holomem
    #[serde(skip_serializing_if = "is_default")]
    pub limited: bool, // support
    #[serde(skip_serializing_if = "is_default")]
    pub oshi_skills: Vec<OshiSkill>, // oshi
    #[serde(skip_serializing_if = "is_default")]
    pub keywords: Vec<Keyword>, // holomem
    #[serde(skip_serializing_if = "is_default")]
    pub arts: Vec<Art>, // holomem
    #[serde(skip_serializing_if = "is_default")]
    #[serde(rename = "text")]
    pub ability_text: AbilityText, // support, cheer
    #[serde(skip_serializing_if = "is_default")]
    pub extra: Option<Extra>, // holomem, support
    #[serde(skip_serializing_if = "is_default")]
    pub tags: Vec<Tag>, // holomem, support
    /// Words to search the card with, from the "Meta Tags" of @ogbajoj's sheet: nicknames and
    /// romaji ("teki", "giriwaru"), and what the card does ("draw", "gravity"), in lowercase. They
    /// are not the tags printed on the card.
    #[serde(skip_serializing_if = "is_default")]
    pub meta_tags: Vec<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub baton_pass: Vec<Color>, // holomem
    pub max_amount: Localized<u32>, //different restrictions per language
    pub illustrations: Vec<CardIllustration>,
}

impl Card {
    pub fn names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = [self.name.japanese.as_deref(), self.name.english.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        names.dedup();

        // handle FUWAMOCO oshi
        if self.card_type == CardType::OshiHoloMember
            && names.iter().any(|&name| name.contains("FUWAMOCO"))
        {
            for name in [
                "フワワ・アビスガード",
                "モココ・アビスガード",
                "Fuwawa Abyssgard",
                "Mococo Abyssgard",
            ] {
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }

        // handle "このホロメンは〈ときのそら〉〈AZKi〉としても扱う"
        // handle "This holomem is also regarded as 〈Tokino Sora〉〈AZKi〉"
        if let Some(extra) = &self.extra
            && (extra
                .japanese
                .as_ref()
                .is_some_and(|jp| jp.contains("このホロメンは") && jp.contains("としても扱う"))
                || extra
                    .english
                    .as_ref()
                    .map(|en| en.to_lowercase())
                    .is_some_and(|en| en.contains("this holomem is also regarded as")))
        {
            // extract names between 〈〉 and <>
            for extra in [extra.japanese.as_deref(), extra.english.as_deref()]
                .into_iter()
                .flatten()
            {
                for part in extra.split('〈').skip(1) {
                    if let Some(name) = part.split('〉').next()
                        && !names.contains(&name)
                    {
                        names.push(name);
                    }
                }
                for part in extra.split('<').skip(1) {
                    if let Some(name) = part.split('>').next()
                        && !names.contains(&name)
                    {
                        names.push(name);
                    }
                }
            }
        }

        names
    }
}

// Oshi skills
// - kind
// - holo power
// - name
// - ability text
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[serde(default)]
pub struct OshiSkill {
    #[serde(skip_serializing_if = "is_default")]
    pub kind: OshiSkillKind,
    #[serde(skip_serializing_if = "is_default")]
    pub holo_power: Option<HoloPower>, // normal and special skills only
    #[serde(serialize_with = "Localized::full_serialize")]
    pub name: Localized<String>,
    #[serde(rename = "text")]
    pub ability_text: AbilityText,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OshiSkillKind {
    #[default]
    Normal,
    Special,
    Stage,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoloPower {
    X,
    #[serde(untagged)]
    Basic(u32),
}

impl TryFrom<String> for HoloPower {
    type Error = ParseIntError;

    fn try_from(value: String) -> std::result::Result<Self, Self::Error> {
        if value.eq_ignore_ascii_case("x") {
            Ok(Self::X)
        } else {
            Ok(Self::Basic(value.parse()?))
        }
    }
}

impl From<HoloPower> for String {
    fn from(value: HoloPower) -> Self {
        match value {
            HoloPower::Basic(dmg) => format!("{dmg}"),
            HoloPower::X => "x".into(),
        }
    }
}

// Keywords
// - collab effect
// - bloom effect
// - gift
// - name
// - ability text
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[serde(default)]
pub struct Keyword {
    #[serde(rename = "type")]
    pub effect: KeywordEffect,
    #[serde(serialize_with = "Localized::full_serialize")]
    pub name: Localized<String>,
    #[serde(rename = "text")]
    pub ability_text: AbilityText,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum KeywordEffect {
    Collab,
    Bloom,
    Gift,
    #[default]
    Other,
}

// Arts
// - cheers
// - name
// - basic power
// - advantage
// - ability text
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[serde(default)]
pub struct Art {
    pub cheers: Vec<Color>,
    #[serde(serialize_with = "Localized::full_serialize")]
    pub name: Localized<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub power: ArtPower,
    #[serde(skip_serializing_if = "is_default")]
    pub advantage: Option<(Color, u32)>,
    #[serde(skip_serializing_if = "is_default")]
    #[serde(rename = "text")]
    pub ability_text: Option<AbilityText>,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
#[serde(into = "String")]
#[serde(try_from = "String")]
pub enum ArtPower {
    Basic(u32),
    Plus(u32),
    Minus(u32),
    PlusMinus(u32),
    Multiple(u32),
    #[default]
    Uncertain,
}

impl TryFrom<String> for ArtPower {
    type Error = ParseIntError;

    fn try_from(value: String) -> std::result::Result<Self, Self::Error> {
        if value == "?" {
            Ok(Self::Uncertain)
        } else if value.ends_with('+') {
            Ok(Self::Plus(value.trim_end_matches('+').parse()?))
        } else if value.ends_with('-') {
            Ok(Self::Minus(value.trim_end_matches('-').parse()?))
        } else if value.ends_with("±") {
            Ok(Self::PlusMinus(value.trim_end_matches("±").parse()?))
        } else if value.ends_with('x') {
            Ok(Self::Multiple(value.trim_end_matches('x').parse()?))
        } else {
            Ok(Self::Basic(value.parse()?))
        }
    }
}

impl From<ArtPower> for String {
    fn from(value: ArtPower) -> Self {
        match value {
            ArtPower::Basic(dmg) => format!("{dmg}"),
            ArtPower::Plus(dmg) => format!("{dmg}+"),
            ArtPower::Minus(dmg) => format!("{dmg}-"),
            ArtPower::PlusMinus(dmg) => format!("{dmg}±"),
            ArtPower::Multiple(dmg) => format!("{dmg}x"),
            ArtPower::Uncertain => "?".into(),
        }
    }
}

// Ability text
pub type AbilityText = Localized<String>;

// Extras
pub type Extra = Localized<String>;

// Tags
pub type Tag = Localized<String>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct CardReference {
    card_number: String,
    rarity: CardRarity,
    id: IllustrationId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IllustrationId {
    Index(usize), // only valid for a specific database
    ManageId(Localized<u32>),
    DeltaArtIndex(u32),
    HoloburiArtKey(String),
    ImageHash(String),
}

impl CardReference {
    pub fn find_in<'a>(&self, db: &'a CardsDatabase) -> Option<&'a CardIllustration> {
        let illustrations = &db.get(&self.card_number)?.illustrations;
        match &self.id {
            IllustrationId::Index(i) => illustrations.get(*i),
            IllustrationId::ManageId(manage_id) => illustrations.iter().find(|illust| {
                illust
                    .manage_id
                    .japanese
                    .as_ref()
                    .zip(manage_id.japanese.as_ref())
                    .is_some_and(|(ids, manage_id)| ids.contains(manage_id))
                    || illust
                        .manage_id
                        .english
                        .as_ref()
                        .zip(manage_id.english.as_ref())
                        .is_some_and(|(ids, manage_id)| ids.contains(manage_id))
            }),
            IllustrationId::DeltaArtIndex(index) => illustrations.iter().find(|illust| {
                illust.rarity == self.rarity && illust.delta_art_index == Some(*index)
            }),
            IllustrationId::HoloburiArtKey(art_key) => illustrations.iter().find(|illust| {
                illust.rarity == self.rarity
                    && illust.holoburi_art_key.as_deref() == Some(art_key.as_str())
            }),
            IllustrationId::ImageHash(hash) => {
                // a rarity mismatch weighs as much as an image distance of 100 (distances
                // are ranked x10), the CLI's tolerance between rarities
                const RARITY_MISMATCH_RANK: u64 = 1000;
                // find the most likely match by image hash, but also check rarity to avoid mismatches
                let mut dists: Vec<_> = illustrations
                    .iter()
                    .enumerate()
                    .map(|(idx, illust)| {
                        let dist = dist_hash(hash, &illust.img_hash);

                        (illust, dist, idx)
                    })
                    .collect();

                // sort by best dist
                dists.sort_by_cached_key(|(illust, dist, idx)| {
                    let dist = *dist;
                    // have rarity and release date influence the matching
                    let rarity_rank = if illust.rarity != self.rarity {
                        RARITY_MISMATCH_RANK
                    } else {
                        0
                    };
                    let id_rank = *idx as u64;
                    let dist_rank = dist.saturating_mul(10);
                    rarity_rank
                        .saturating_add(id_rank)
                        .saturating_add(dist_rank)
                });

                dists.first().map(|(illust, _, _)| *illust)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum CardRarity {
    // Standard rarities
    // C
    Common,
    // U
    Uncommon,
    // R
    Rare,
    // RR
    DoubleRare,
    // OC
    OshiHoloMemberCommon,
    // OSR
    OshiHoloMemberSuperRare,
    // Parallel rarities
    // S
    Special,
    // SR
    SpecialRare,
    // SY
    SpecialCheer,
    // UR
    UltraRare,
    // HR
    HoloMemberRare,
    // OUR
    OshiHoloMemberUltraRare,
    // SEC
    Secret,
    // P
    Promo,
    // ...
    Other(String),
}

impl From<String> for CardRarity {
    fn from(value: String) -> Self {
        match value.to_ascii_uppercase().as_str() {
            "C" => CardRarity::Common,
            "U" => CardRarity::Uncommon,
            "R" => CardRarity::Rare,
            "RR" => CardRarity::DoubleRare,
            "OSR" => CardRarity::OshiHoloMemberSuperRare,
            "OC" => CardRarity::OshiHoloMemberCommon,
            "S" => CardRarity::Special,
            "SR" => CardRarity::SpecialRare,
            "SY" => CardRarity::SpecialCheer,
            "UR" => CardRarity::UltraRare,
            "HR" => CardRarity::HoloMemberRare,
            "OUR" => CardRarity::OshiHoloMemberUltraRare,
            "SEC" => CardRarity::Secret,
            "P" => CardRarity::Promo,
            other => CardRarity::Other(other.to_string()),
        }
    }
}

impl From<CardRarity> for String {
    fn from(value: CardRarity) -> Self {
        match value {
            CardRarity::Common => "C".into(),
            CardRarity::Uncommon => "U".into(),
            CardRarity::Rare => "R".into(),
            CardRarity::DoubleRare => "RR".into(),
            CardRarity::OshiHoloMemberSuperRare => "OSR".into(),
            CardRarity::OshiHoloMemberCommon => "OC".into(),
            CardRarity::Special => "S".into(),
            CardRarity::SpecialRare => "SR".into(),
            CardRarity::SpecialCheer => "SY".into(),
            CardRarity::UltraRare => "UR".into(),
            CardRarity::HoloMemberRare => "HR".into(),
            CardRarity::OshiHoloMemberUltraRare => "OUR".into(),
            CardRarity::Secret => "SEC".into(),
            CardRarity::Promo => "P".into(),
            CardRarity::Other(other) => other,
        }
    }
}

impl Display for CardRarity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", String::from(self.clone()))
    }
}

impl Default for CardRarity {
    fn default() -> Self {
        CardRarity::Other("?".to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[serde(default)]
pub struct CardIllustration {
    pub card_number: String,
    pub manage_id: Localized<BTreeSet<u32>>, // unique ids in Deck Log
    pub rarity: CardRarity,
    pub illustrator: Option<String>,
    /// Expansion codes of the products this printing is released in, as listed on the official
    /// card page (JP "収録商品", EN "Card Set"), in page order, e.g. ["hSD01", "hBP01"]. The
    /// details are in the [`ProductsDatabase`], see [`CardIllustration::products_in`]. Card pools
    /// of tournament formats (Selection Cups) are not products and are not listed.
    #[serde(skip_serializing_if = "is_default")]
    pub products: Localized<Vec<String>>,
    /// How this printing was distributed, from @ogbajoj's sheet, e.g. "VJump November 2024",
    /// "Pavolia Reine 2024 birthday merch full set bonus", "Basic PR Pack vol 5". First the lines
    /// of the "Source(s)" column of the printing's row, then the PR packs it is in (the
    /// "JP PR Pack contents" / "EN PR Pack contents" tabs) that the column doesn't already name.
    /// Set for promos. A line that is only the name of one of the printing's `products` (the art
    /// of sets and collections, e.g. "1st Anniversary Celebration Set") is not repeated here, the
    /// product says it. Prize variants with the same art share the row of their card. As the sheet says, a
    /// source line is japanese unless tagged "(EN)" (or "(JP and EN)"), and a printing only has
    /// the source lines of the languages it is released in. A PR pack can be in a language the
    /// printing is not released in yet: a pack announced with the english version of a japanese
    /// promo.
    #[serde(skip_serializing_if = "is_default")]
    pub promo_sources: Localized<Vec<String>>,
    #[serde(serialize_with = "Localized::full_serialize")]
    pub img_path: Localized<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub img_last_modified: Localized<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub img_hash: String,
    /// A blurred preview of the saved image of this illustration, to show while the image
    /// loads: a 54-character [`cardhash`] string, decoded with [`cardhash::decode`]. Made from
    /// the image the hash comes from for an official illustration, otherwise from the saved
    /// image, the Japanese one first. Empty when there is no saved image.
    #[serde(skip_serializing_if = "is_default")]
    pub img_placeholder: String,
    pub ogbajoj_sheet_cells: Option<BTreeSet<(SheetId, SheetCell)>>,
    #[serde(skip_serializing_if = "is_default")]
    pub similarity_index: u32,
    pub yuyutei_sell_paths: Option<BTreeSet<String>>,
    pub tcgplayer_product_ids: Option<BTreeSet<u32>>,
    pub delta_art_index: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holoburi_art_key: Option<String>,
}

/// A product cards are released in (booster pack, start deck, PR cards, set, collection, ...),
/// from the official sites. The key in [`ProductsDatabase`] is its expansion code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[serde(default)]
pub struct Product {
    /// Name on the official site, cleaned of extra whitespace,
    /// e.g. "ブースターパック「ボリュームヴォルテックス」", "Booster Pack – Blooming Radiance", "PRカード".
    #[serde(skip_serializing_if = "is_default")]
    pub name: Localized<String>,
    /// Release date as ISO 8601 "YYYY-MM-DD", when the site lists one (PR cards don't have one).
    #[serde(skip_serializing_if = "is_default")]
    pub release_date: Localized<String>,
    /// The site's category (its `cat` class), currently one of "boosters", "decks", "pr" or
    /// "accessories" (sets and collections with cards are accessories too). Kept as the site's
    /// token, new categories may appear.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Page of the product (the "MORE" link), when the site has one.
    #[serde(skip_serializing_if = "is_default")]
    pub url: Localized<String>,
    /// The official name without its wrapping: boosters by their set name ("ボリュームヴォルテックス"
    /// for "ブースターパック「ボリュームヴォルテックス」", "Blooming Radiance" for "Booster Pack –
    /// Blooming Radiance"), other products with their kind but without 「」, spaced dash and 【】
    /// notes ("Start Deck Tokino Sora & AZKi"). In line with @ogbajoj's sheet, a name that ends
    /// with the sheet's name of the product is shortened to it ("1st Anniversary Celebration Set"),
    /// otherwise the name of the game stays ("hololive OFFICIAL CARD GAME ツインウエハース" has no
    /// short name). Only set when it differs from `name`.
    #[serde(skip_serializing_if = "is_default")]
    pub short_name: Localized<String>,
    /// Translation of the name from @ogbajoj's sheet, for products the official site doesn't name
    /// in that language (e.g. japanese only products in english). In the style of `short_name`:
    /// boosters by their set name ("Volume Vortex"), other products with their kind ("Start Deck
    /// Amane Kanata").
    #[serde(skip_serializing_if = "is_default")]
    pub unofficial_name: Localized<String>,
}

impl Product {
    /// The name to show in a language: the official one (short or full), otherwise the
    /// unofficial translation. The `bool` is whether the name is official.
    pub fn display_name(&self, language: Language, short: bool) -> Option<(&str, bool)> {
        let official = if short {
            self.short_name
                .value(language)
                .as_ref()
                .or(self.name.value(language).as_ref())
        } else {
            self.name.value(language).as_ref()
        };
        official.map(|name| (name.as_str(), true)).or_else(|| {
            self.unofficial_name
                .value(language)
                .as_ref()
                .map(|name| (name.as_str(), false))
        })
    }
}

impl CardIllustration {
    /// The products of this printing in a language, in page order, with their details from the
    /// catalog (`None` if the catalog doesn't have the expansion code).
    pub fn products_in<'a>(
        &'a self,
        language: Language,
        products: &'a ProductsDatabase,
    ) -> Vec<(&'a str, Option<&'a Product>)> {
        self.products
            .value(language)
            .iter()
            .flatten()
            .map(|code| (code.as_str(), products.get(code)))
            .collect()
    }

    pub fn to_card_ref(card: &CardIllustration) -> Option<CardReference> {
        let id = if let Some(managed_id) =
            card.manage_id.japanese.as_ref().and_then(|ids| ids.first())
        {
            IllustrationId::ManageId(Localized::new(Language::Japanese, *managed_id))
        } else if let Some(managed_id) = card.manage_id.english.as_ref().and_then(|ids| ids.first())
        {
            IllustrationId::ManageId(Localized::new(Language::English, *managed_id))
        } else if let Some(delta_art_index) = card.delta_art_index {
            IllustrationId::DeltaArtIndex(delta_art_index)
        } else if let Some(art_key) = &card.holoburi_art_key {
            IllustrationId::HoloburiArtKey(art_key.clone())
        } else if !card.img_hash.is_empty() {
            IllustrationId::ImageHash(card.img_hash.clone())
        } else {
            return None; // cannot create a reference without an id
        };

        Some(CardReference {
            card_number: card.card_number.clone(),
            rarity: card.rarity.clone(),
            id,
        })
    }

    pub fn official_site_urls(&self, language: Language) -> Vec<String> {
        self.manage_id
            .value(language)
            .iter()
            .flatten()
            .map(|id| match language {
                Language::Japanese => {
                    format!("https://hololive-official-cardgame.com/cardlist/?id={id}")
                }
                Language::English => {
                    format!("https://en.hololive-official-cardgame.com/cardlist/?id={id}")
                }
            })
            .collect()
    }

    pub fn yuyutei_urls(&self) -> Vec<String> {
        self.yuyutei_sell_paths
            .iter()
            .flatten()
            .map(|path| format!("https://yuyu-tei.jp/sell{path}"))
            .collect()
    }

    pub fn tcgplayer_urls(&self) -> Vec<String> {
        self.tcgplayer_product_ids
            .iter()
            .flatten()
            .map(|id| format!("https://www.tcgplayer.com/product/{id}"))
            .collect()
    }

    pub fn ogbajoj_sheet_urls(&self) -> Vec<String> {
        const SPREADSHEET_ID: &str = "1IdaueY-Jw8JXjYLOhA9hUd2w0VRBao9Z1URJwmCWJ64";
        self.ogbajoj_sheet_cells
            .iter()
            .flatten()
            .map(|(sheet_id, cell)| {
                format!(
                    "https://docs.google.com/spreadsheets/d/{}/view?gid={}#range={}",
                    SPREADSHEET_ID, sheet_id, cell
                )
            })
            .collect()
    }
}

pub type SheetId = u64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SheetCell(String);

impl SheetCell {
    /// Creates a `SheetCell` from 1-based row and column indices.
    pub fn from_row_col(row: usize, col: usize) -> Self {
        let mut col = col - 1; // convert to 0-based index
        let mut col_str = String::new();

        loop {
            let remainder = col % 26;
            col_str.insert(0, (b'A' + remainder as u8) as char);
            if col < 26 {
                break;
            }
            col = col / 26 - 1;
        }

        SheetCell(format!("{}{}", col_str, row))
    }

    /// Converts the `SheetCell` to 1-based row and column indices.
    pub fn to_row_col(&self) -> Option<(usize, usize)> {
        let mut col = 0;
        let mut row_str = String::new();

        for c in self.0.chars() {
            if c.is_ascii_alphabetic() {
                col = col * 26 + (c.to_ascii_uppercase() as usize - 'A' as usize + 1);
            } else if c.is_ascii_digit() {
                row_str.push(c);
            } else {
                return None; // invalid character
            }
        }

        let row: usize = row_str.parse().ok()?;
        Some((row, col)) // 1-based index
    }
}

impl Deref for SheetCell {
    type Target = String;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl PartialOrd for SheetCell {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SheetCell {
    fn cmp(&self, other: &Self) -> Ordering {
        // use Reverse to pull None at the end, while keeping original order for Some values
        (Reverse(self.to_row_col().as_ref().map(Reverse)),)
            .cmp(&(Reverse(other.to_row_col().as_ref().map(Reverse)),))
    }
}

impl From<String> for SheetCell {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl Display for SheetCell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

fn is_default<T: Default + Eq>(value: &T) -> bool {
    value == &T::default()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardOrderingHelper<'c, 'o> {
    card: &'c Card,
    options: &'o CardOrderingOptions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardOrderingOptions {
    ordering_fields: Vec<CardOrderingField>,
    oshi_bias: Option<Card>,
    color_bias: Vec<Color>,
    tag_bias: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardOrderingField {
    CardType,
    Colors,
    Member,
    BloomLevel,
    Buzz,
    AttachText,
    CardNumber,
}

/// Talent names, in the order of the official website:
/// https://hololive.hololivepro.com/en/talents
const HOLOMEM_NAMES: &[&str] = &[
    // Gen 0
    "ときのそら",
    "Tokino Sora",
    "ロボ子さん",
    "Robocosan",
    "AZKi",
    "AZKi",
    "さくらみこ",
    "Sakura Miko",
    "星街すいせい",
    "Hoshimachi Suisei",
    // Gen 1
    "アキ・ローゼンタール",
    "Aki Rosenthal",
    "赤井はあと",
    "Akai Haato",
    "白上フブキ",
    "Shirakami Fubuki",
    "夏色まつり",
    "Natsuiro Matsuri",
    // Gen 2
    "紫咲シオン",
    "Murasaki Shion",
    "百鬼あやめ",
    "Nakiri Ayame",
    "癒月ちょこ",
    "Yuzuki Choco",
    "大空スバル",
    "Oozora Subaru",
    "湊あくあ",
    "Minato Aqua",
    // GAMERS
    "大神ミオ",
    "Ookami Mio",
    "猫又おかゆ",
    "Nekomata Okayu",
    "戌神ころね",
    "Inugami Korone",
    // Gen 3
    "兎田ぺこら",
    "Usada Pekora",
    "不知火フレア",
    "Shiranui Flare",
    "白銀ノエル",
    "Shirogane Noel",
    "宝鐘マリン",
    "Houshou Marine",
    // Gen 4
    "天音かなた",
    "Amane Kanata",
    "角巻わため",
    "Tsunomaki Watame",
    "常闇トワ",
    "Tokoyami Towa",
    "姫森ルーナ",
    "Himemori Luna",
    "桐生ココ",
    "Kiryu Coco",
    // Gen 5
    "雪花ラミィ",
    "Yukihana Lamy",
    "桃鈴ねね",
    "Momosuzu Nene",
    "獅白ぼたん",
    "Shishiro Botan",
    "尾丸ポルカ",
    "Omaru Polka",
    // holoX
    "ラプラス・ダークネス",
    "La+ Darknesss",
    "鷹嶺ルイ",
    "Takane Lui",
    "博衣こより",
    "Hakui Koyori",
    "沙花叉クロヱ",
    "Sakamata Chloe",
    "風真いろは",
    "Kazama Iroha",
    // Indonesia
    "アユンダ・リス",
    "Ayunda Risu",
    "ムーナ・ホシノヴァ",
    "Moona Hoshinova",
    "アイラニ・イオフィフティーン",
    "Airani Iofifteen",
    "クレイジー・オリー",
    "Kureiji Ollie",
    "アーニャ・メルフィッサ",
    "Anya Melfissa",
    "パヴォリア・レイネ",
    "Pavolia Reine",
    "ベスティア・ゼータ",
    "Vestia Zeta",
    "カエラ・コヴァルスキア",
    "Kaela Kovalskia",
    "こぼ・かなえる",
    "Kobo Kanaeru",
    // English - Myth
    "森カリオペ",
    "Mori Calliope",
    "小鳥遊キアラ",
    "Takanashi Kiara",
    "一伊那尓栖",
    "Ninomae Ina'nis",
    "がうる・ぐら",
    "Gawr Gura",
    "ワトソン・アメリア",
    "Watson Amelia",
    // Project: HOPE
    "IRyS",
    "IRyS",
    // Council
    "オーロ・クロニー",
    "Ouro Kronii",
    "七詩ムメイ",
    "Nanashi Mumei",
    "ハコス・ベールズ",
    "Hakos Baelz",
    "九十九佐命",
    "Tsukumo Sana",
    "セレス・ファウナ",
    "Ceres Fauna",
    // Advent
    "シオリ・ノヴェラ",
    "Shiori Novella",
    "古石ビジュー",
    "Koseki Bijou",
    "ネリッサ・レイヴンクロフト",
    "Nerissa Ravencroft",
    "フワワ・アビスガード",
    "Fuwawa Abyssgard",
    "モココ・アビスガード",
    "Mococo Abyssgard",
    // Justice
    "エリザベス・ローズ・ブラッドフレイム",
    "Elizabeth Rose Bloodflame",
    "ジジ・ムリン",
    "Gigi Murin",
    "セシリア・イマーグリーン",
    "Cecilia Immergreen",
    "ラオーラ・パンテーラ",
    "Raora Panthera",
    // DEV_IS - ReGLOSS
    "火威青",
    "Hiodoshi Ao",
    "音乃瀬奏",
    "Otonose Kanade",
    "一条莉々華",
    "Ichijou Ririka",
    "儒烏風亭らでん",
    "Juufuutei Raden",
    "轟はじめ",
    "Todoroki Hajime",
    // FLOW GLOW
    "響咲リオナ",
    "Isaki Riona",
    "虎金妃笑虎",
    "Koganei Niko",
    "水宮枢",
    "Mizumiya Su",
    "輪堂千速",
    "Rindo Chihaya",
    "綺々羅々ヴィヴィ",
    "Kikirara Vivi",
    // ASOBI★MAWARI-TAI!
    "熱千めら",
    "Achichi Mela",
    "宙科そぴあ",
    "Sorashina Sopia",
    "鈴鳴つづり",
    "Suzuna Tsuzuri",
    "百灯キョーコ",
    "Hyakuto Kyoko",
    // holoAN
    "井月みちる",
    "Izuki Michiru",
    "花園さやか",
    "Hanazono Sayaka",
    "風白ゆき",
    "Kazeshiro Yuki",
    "春先のどか",
    "Harusaki Nodoka",
    // Staff
    "友人A（えーちゃん）",
    "Friend A (A-chan)",
];

/// Lowercase once: the card sort looks them up on every comparison.
static HOLOMEM_NAMES_LOWERCASE: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
    HOLOMEM_NAMES
        .iter()
        .map(|name| name.to_lowercase())
        .collect()
});

impl Default for CardOrderingOptions {
    fn default() -> Self {
        use CardOrderingField::*;
        CardOrderingOptions {
            ordering_fields: vec![
                CardType, Colors, Member, BloomLevel, Buzz, AttachText, CardNumber,
            ],
            oshi_bias: None,
            color_bias: vec![],
            tag_bias: vec![],
        }
    }
}

impl CardOrderingOptions {
    pub fn member_first() -> CardOrderingOptions {
        use CardOrderingField::*;
        CardOrderingOptions {
            ordering_fields: vec![
                CardType, Member, BloomLevel, Buzz, Colors, AttachText, CardNumber,
            ],
            ..Self::default()
        }
    }

    pub fn deck_sort(
        oshi_bias: Option<Card>,
        color_bias: Vec<Color>,
        tag_bias: Vec<String>,
    ) -> CardOrderingOptions {
        CardOrderingOptions {
            oshi_bias,
            color_bias,
            tag_bias,
            ..Self::member_first()
        }
    }

    pub fn for_card<'o, 'c>(&'o self, card: &'c Card) -> CardOrderingHelper<'c, 'o> {
        CardOrderingHelper {
            card,
            options: self,
        }
    }

    fn holomem_order(&self, text: &str) -> usize {
        // Check if the text contains any of the names, with a bias towards the oshi's names if applicable
        let text = text.to_lowercase();
        let oshi_names = self
            .oshi_bias
            .as_ref()
            .map(|card| card.names())
            .unwrap_or_default();
        oshi_names
            .iter()
            .position(|name| text.contains(name.to_lowercase().as_str()))
            .or_else(|| {
                HOLOMEM_NAMES_LOWERCASE
                    .iter()
                    .position(|name| text.contains(name.as_str()))
                    .map(|idx| oshi_names.len() + idx)
            })
            .unwrap_or(usize::MAX)
    }

    fn card_type_key(&self, card: &Card) -> (CardType, bool) {
        // put colorless cards at the end, including spots
        (
            card.card_type,
            card.colors.first().unwrap_or(&Color::Colorless) == &Color::Colorless,
        )
    }

    fn color_key<'a>(&self, card: &'a Card) -> (Reverse<Option<bool>>, Reverse<bool>, &'a [Color]) {
        // add oshi bias here by checking if any of the colors match the oshi's colors, and putting those first
        // then put any cheer colors, then the rest
        (
            Reverse(
                self.oshi_bias
                    .as_ref()
                    .map(|o| o.colors.iter().any(|c| card.colors.contains(c))),
            ),
            Reverse(self.color_bias.iter().any(|c| card.colors.contains(c))),
            &card.colors,
        )
    }

    fn member_key(&self, card: &Card) -> (Reverse<usize>, usize) {
        // for members, we want to sort by the order of their names in the official website
        let names = card.names().join(",");
        let member_order = self.holomem_order(&names);

        // then relevant tags like branch, gen, theme, etc.
        let tag_count = card
            .tags
            .iter()
            .filter(|tag| {
                self.tag_bias.iter().any(|bias| {
                    tag.japanese.as_ref() == Some(bias) || tag.english.as_ref() == Some(bias)
                })
            })
            .count();

        (Reverse(tag_count), member_order)
    }
}

impl<'c, 'o> Ord for CardOrderingHelper<'c, 'o> {
    fn cmp(&self, other: &Self) -> Ordering {
        if self.options != other.options {
            panic!("Cannot compare CardOrderingHelper with different options");
        }

        let CardOrderingHelper { card, options } = self;
        let CardOrderingHelper { card: other, .. } = other;

        for field in &options.ordering_fields {
            match field {
                CardOrderingField::CardType => {
                    // Sort by: Card type
                    let self_type = options.card_type_key(card);
                    let other_type = options.card_type_key(other);
                    let type_ordering = self_type.cmp(&other_type);
                    if type_ordering != Ordering::Equal {
                        // println!(
                        //     "Comparing {} ({:?}) with {} ({:?}) -> {:?}",
                        //     card.card_number, card.card_type, other.card_number, other.card_type, type_ordering
                        // );
                        return type_ordering;
                    }
                }
                CardOrderingField::Colors => {
                    // Sort by: Colors
                    let self_colors = options.color_key(card);
                    let other_colors = options.color_key(other);
                    let color_ordering = self_colors.cmp(&other_colors);
                    if color_ordering != Ordering::Equal {
                        // println!(
                        //     "Comparing {} ({:?}) with {} ({:?}) -> {:?}",
                        //     card.card_number, card.colors, other.card_number, other.colors, color_ordering
                        // );
                        return color_ordering;
                    }
                }
                CardOrderingField::Member => {
                    // Sort by: Members
                    if card.card_type == CardType::OshiHoloMember
                        || card.card_type == CardType::HoloMember
                    {
                        let self_member = options.member_key(card);
                        let other_member = options.member_key(other);
                        let member_ordering = self_member.cmp(&other_member);
                        if member_ordering != Ordering::Equal {
                            // println!(
                            //     "Comparing {} ({:?}) with {} ({:?}) -> {:?}",
                            //     self.card_number,
                            //     self.name.japanese,
                            //     other.card_number,
                            //     other.name.japanese,
                            //     member_ordering
                            // );
                            return member_ordering;
                        }
                    }
                }
                CardOrderingField::BloomLevel => {
                    // Sort by: Bloom Level
                    if card.card_type == CardType::HoloMember {
                        let bloom_ordering = card.bloom_level.cmp(&other.bloom_level);
                        if bloom_ordering != Ordering::Equal {
                            // println!(
                            //     "Comparing {} ({:?}) with {} ({:?}) -> {:?}",
                            //     card.card_number,
                            //     card.bloom_level,
                            //     other.card_number,
                            //     other.bloom_level,
                            //     bloom_ordering
                            // );
                            return bloom_ordering;
                        }
                    }
                }
                CardOrderingField::Buzz => {
                    // Sort by: Buzz
                    if card.card_type == CardType::HoloMember {
                        let buzz_ordering = card.buzz.cmp(&other.buzz);
                        if buzz_ordering != Ordering::Equal {
                            // println!(
                            //     "Comparing {} ({:?}) with {} ({:?}) -> {:?}",
                            //     card.card_number, card.buzz, other.card_number, other.buzz, buzz_ordering
                            // );
                            return buzz_ordering;
                        }
                    }
                }
                CardOrderingField::AttachText => {
                    // Sort by: Tool/Mascot/Fan members
                    if card.card_type == CardType::Support(SupportType::Tool)
                        || card.card_type == CardType::Support(SupportType::Mascot)
                        || card.card_type == CardType::Support(SupportType::Fan)
                    {
                        let self_text: String = card
                            .oshi_skills
                            .iter()
                            .flat_map(|skill| {
                                [
                                    skill.ability_text.japanese.as_ref(),
                                    skill.ability_text.english.as_ref(),
                                ]
                            })
                            .chain(card.keywords.iter().flat_map(|keyword| {
                                [
                                    keyword.ability_text.japanese.as_ref(),
                                    keyword.ability_text.english.as_ref(),
                                ]
                            }))
                            .chain(card.arts.iter().flat_map(|art| {
                                art.ability_text
                                    .iter()
                                    .flat_map(|t| [t.japanese.as_ref(), t.english.as_ref()])
                            }))
                            .chain([
                                card.ability_text.japanese.as_ref(),
                                card.ability_text.english.as_ref(),
                            ])
                            .flatten()
                            .cloned()
                            .collect();
                        let other_text: String = other
                            .oshi_skills
                            .iter()
                            .flat_map(|skill| {
                                [
                                    skill.ability_text.japanese.as_ref(),
                                    skill.ability_text.english.as_ref(),
                                ]
                            })
                            .chain(other.keywords.iter().flat_map(|keyword| {
                                [
                                    keyword.ability_text.japanese.as_ref(),
                                    keyword.ability_text.english.as_ref(),
                                ]
                            }))
                            .chain(other.arts.iter().flat_map(|art| {
                                art.ability_text
                                    .iter()
                                    .flat_map(|t| [t.japanese.as_ref(), t.english.as_ref()])
                            }))
                            .chain([
                                other.ability_text.japanese.as_ref(),
                                other.ability_text.english.as_ref(),
                            ])
                            .flatten()
                            .cloned()
                            .collect();

                        let self_order = options.holomem_order(&self_text);
                        let other_order = options.holomem_order(&other_text);
                        let ordering = self_order.cmp(&other_order);
                        if ordering != Ordering::Equal {
                            // println!(
                            //     "Comparing {} ({:?}) with {} ({:?}) -> {:?}",
                            //     card.card_number,
                            //     card.text.japanese,
                            //     other.card_number,
                            //     other.text.japanese,
                            //     ordering
                            // );
                            return ordering;
                        }
                    }
                }
                CardOrderingField::CardNumber => {
                    // Final fallback: compare by card number
                    let ordering = card.card_number.cmp(&other.card_number);
                    if ordering != Ordering::Equal {
                        // println!(
                        //     "Comparing {} with {} -> {:?}",
                        //     card.card_number, other.card_number, ordering
                        // );
                        return ordering;
                    }
                }
            }
        }

        // it's the same card
        Ordering::Equal
    }
}

impl<'c, 'o> PartialOrd for CardOrderingHelper<'c, 'o> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub type QnaDatabase = BTreeMap<QnaNumber, Qna>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[serde(default)]
pub struct Qna {
    pub qna_number: String,
    /// The date (YYYY-MM-DD) of the Q&A on each official site. The english site publishes its
    /// translations later, so its date is different.
    #[serde(serialize_with = "Localized::full_serialize")]
    #[serde(deserialize_with = "deserialize_qna_date")]
    pub date: Localized<String>,
    #[serde(serialize_with = "Localized::full_serialize")]
    pub question: Localized<String>,
    #[serde(serialize_with = "Localized::full_serialize")]
    pub answer: Localized<String>,
    #[serde(skip_serializing_if = "is_default")]
    pub referenced_cards: Vec<String>,
}

/// Reads the date of a Q&A, either per language or as the japanese date alone (older files).
fn deserialize_qna_date<'de, D>(deserializer: D) -> Result<Localized<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum QnaDate {
        Japanese(Option<String>),
        Localized(Localized<String>),
    }

    Ok(match QnaDate::deserialize(deserializer)? {
        QnaDate::Japanese(date) => Localized {
            japanese: date,
            english: None,
        },
        QnaDate::Localized(date) => date,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct QnaNumber(String);

impl Deref for QnaNumber {
    type Target = String;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl PartialOrd for QnaNumber {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for QnaNumber {
    fn cmp(&self, other: &Self) -> Ordering {
        let self_num = self.0.trim_start_matches('Q').parse::<u32>().unwrap_or(0);
        let other_num = other.0.trim_start_matches('Q').parse::<u32>().unwrap_or(0);
        self_num.cmp(&other_num)
    }
}

impl From<String> for QnaNumber {
    fn from(value: String) -> Self {
        Self(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(card_type: CardType, japanese: &str, english: &str) -> Card {
        Card {
            name: Localized {
                japanese: Some(japanese.into()),
                english: Some(english.into()),
            },
            card_type,
            ..Default::default()
        }
    }

    #[test]
    fn image_hash_reference_prefers_its_rarity() {
        // a valid perceptual hash, shared by both prints of the same artwork
        let hash = "v2|H32=Uq2rEtSqKHWrYtRzqkxrnfVaVK0rZ5XivFIrrWES1IhqFZLtVKosmqpULZqqV62KcnirZJJFmyxGk2pVcLhSlY6HUlU|CYM=0C0F1C";
        let illustrations: Vec<_> = [CardRarity::Common, CardRarity::Promo]
            .into_iter()
            .map(|rarity| CardIllustration {
                card_number: "hBP01-001".to_owned(),
                rarity,
                img_hash: hash.to_owned(),
                ..Default::default()
            })
            .collect();
        let db: CardsDatabase = [(
            "hBP01-001".to_owned(),
            Card {
                card_number: "hBP01-001".to_owned(),
                illustrations,
                ..Default::default()
            },
        )]
        .into_iter()
        .collect();

        let reference = CardReference {
            card_number: "hBP01-001".to_owned(),
            rarity: CardRarity::Promo,
            id: IllustrationId::ImageHash(hash.to_owned()),
        };
        assert_eq!(
            reference.find_in(&db).map(|illust| &illust.rarity),
            Some(&CardRarity::Promo)
        );
    }

    #[test]
    fn holomem_order_without_oshi() {
        let options = CardOrderingOptions::default();
        assert_eq!(options.holomem_order("ときのそら,Tokino Sora"), 0);
        assert_eq!(options.holomem_order("tokino sora"), 1);
        assert_eq!(options.holomem_order("HOSHIMACHI SUISEI"), 9);
        assert_eq!(options.holomem_order("Not a talent"), usize::MAX);
    }

    #[test]
    fn holomem_order_with_oshi_bias() {
        let oshi = named(
            CardType::OshiHoloMember,
            "星街すいせい",
            "Hoshimachi Suisei",
        );
        let options = CardOrderingOptions::deck_sort(Some(oshi), vec![], vec![]);
        // the oshi's names come first
        assert_eq!(options.holomem_order("星街すいせい,Hoshimachi Suisei"), 0);
        assert_eq!(options.holomem_order("hoshimachi suisei"), 1);
        // other talents are offset by the number of oshi names
        assert_eq!(options.holomem_order("ときのそら"), 2);
        assert_eq!(options.holomem_order("Tokino Sora"), 3);
        assert_eq!(options.holomem_order("Not a talent"), usize::MAX);
    }
}
