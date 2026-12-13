use std::sync::{Arc, LazyLock, OnceLock};

use hocg_fan_sim_assets_model::{CardsDatabase, Language, Qna, QnaDatabase, QnaNumber};
use itertools::Itertools;
use parking_lot::{Mutex, RwLock};
use rayon::iter::{ParallelBridge, ParallelIterator};
use regex::{Captures, Regex};
use reqwest::header::REFERER;
use scraper::{Html, Selector};

use crate::http_client;

/// Imports the Q&As of the official site of the language.
///
/// The japanese site is the reference: it creates the Q&As, and sets their related cards. The
/// english site only adds its translation to the Q&As that already exist, cleaned up by
/// [`fix_english_text`]. The errors that only a person can fix are corrected by [`correct_qnas`],
/// once every source is imported.
pub fn generate_qna(all_qnas: &mut QnaDatabase, language: Language) {
    println!("Retrieve all Q&As from Hololive official site for language: {language:?}");

    let updated_count = Arc::new(Mutex::new(0));
    let all_qnas = Arc::new(RwLock::new(all_qnas));

    // Process pages in parallel
    let _ = (1..)
        .par_bridge()
        .map({
            let updated_count = updated_count.clone();
            let all_qnas = all_qnas.clone();
            move |page| {
                let (url, referrer) = match language {
                    Language::Japanese => (
                        "https://hololive-official-cardgame.com/rules/question/search_ex",
                        "https://hololive-official-cardgame.com/",
                    ),
                    Language::English => (
                        "https://en.hololive-official-cardgame.com/rules/question/search_ex",
                        "https://en.hololive-official-cardgame.com/",
                    ),
                };

                let resp = http_client()
                    .get(url)
                    .query(&[("page", page.to_string().as_str())])
                    .header(REFERER, referrer)
                    .send()
                    .unwrap();

                let content = resp.text().unwrap();

                // no more Q&As in this page
                if content.contains(
                    "<title>hololive OFFICIAL CARD GAME｜ホロライブプロダクション</title>",
                ) || content
                    .contains("<title>hololive OFFICIAL CARD GAME｜hololive production</title>")
                    || content.contains("Page not found")
                {
                    return None;
                }

                // parse the content and update Q&As
                let content = match language {
                    Language::Japanese => content,
                    Language::English => fix_english_html(&content),
                };
                let document = Html::parse_document(&content);
                static QNAS: OnceLock<Selector> = OnceLock::new();
                let qnas = QNAS.get_or_init(|| Selector::parse(".qa-List_Item").unwrap());
                static QNA_NUMBER: OnceLock<Selector> = OnceLock::new();
                let qna_number =
                    QNA_NUMBER.get_or_init(|| Selector::parse(".qa-List_Ttl").unwrap());

                let mut page_updated_count = 0;

                for hololive_qna in document.select(qnas) {
                    let Some(mut qna_number) = hololive_qna
                        .select(qna_number)
                        .next()
                        .map(|c| c.text().collect::<String>())
                    else {
                        println!("Q&A number not found");
                        return None;
                    };

                    // e.g. Q398 (2025.06.11) or Q615 (November 13, 2026)
                    let mut date = None;
                    if let Some((number, date_str)) = qna_number.split_once(' ') {
                        let date_str = date_str
                            .trim()
                            .trim_start_matches('(')
                            .trim_end_matches(')');
                        date = parse_date(date_str);
                        if date.is_none() {
                            eprintln!("Warning: {number}: unknown date format {date_str:?}");
                        }
                        qna_number = number.into();
                    }

                    // Find the Q&A or create it
                    let mut all_qnas = all_qnas.write();
                    let qna = match language {
                        Language::Japanese => {
                            all_qnas.entry(qna_number.clone().into()).or_default()
                        }
                        // the japanese Q&As are the reference
                        Language::English => match all_qnas.get_mut(&qna_number.clone().into()) {
                            Some(qna) => qna,
                            None => {
                                println!("{qna_number} is not a japanese Q&A, skipped");
                                continue;
                            }
                        },
                    };

                    // update Q&A information
                    qna.qna_number = qna_number;
                    *qna.date.value_mut(language) = date;
                    update_qna(qna, &hololive_qna, language);

                    page_updated_count += 1;
                }

                // Increment the total updated count
                *updated_count.lock() += page_updated_count;

                println!("Page {page} done: updated {page_updated_count} Q&As");

                Some(())
            }
        })
        .while_some()
        .max(); // Need this to drive the iterator

    println!("Updated {} Q&As", *updated_count.lock());
}

fn update_qna(qna: &mut Qna, hololive_qna: &scraper::ElementRef, language: Language) {
    // The text of the question or answer, without its "Q" or "A" label
    let text = |selector: &Selector, label: char| {
        hololive_qna
            .select(selector)
            .next()
            .map(|c| c.text().collect::<String>())
            .map(|s| s.strip_prefix(label).map(String::from).unwrap_or(s))
            .map(|s| match language {
                Language::Japanese => fix_japanese_text(&s),
                Language::English => fix_english_text(&s),
            })
    };

    // Question
    static QUESTION: OnceLock<Selector> = OnceLock::new();
    let question = QUESTION.get_or_init(|| Selector::parse(".qa-List_Txt-Q").unwrap());
    *qna.question.value_mut(language) = text(question, 'Q');

    // Answer
    static ANSWER: OnceLock<Selector> = OnceLock::new();
    let answer = ANSWER.get_or_init(|| Selector::parse(".qa-List_Txt-A").unwrap());
    *qna.answer.value_mut(language) = text(answer, 'A');

    // Relation, from the japanese site: the english one leaves out the cards that are not
    // released in english
    if language == Language::English && !qna.referenced_cards.is_empty() {
        return;
    }
    static RELATION: OnceLock<Selector> = OnceLock::new();
    let info = RELATION.get_or_init(|| Selector::parse(".relation").unwrap());
    let mut relations = hololive_qna
        .select(info)
        .next()
        .map(|c| c.text().collect::<String>())
        .into_iter()
        .flat_map(|s| {
            s.lines()
                .skip(1) // skip 関連カード / Related Cards
                .map(|line| line.trim().trim_start_matches('['))
                // e.g. [hBP07-106：ハトタウロス] or [hBP07-106: Pigeotaurus]
                .filter_map(|line| line.split_once(['：', ':']))
                .map(|(card_number, _)| card_number.trim().to_string())
                .filter(|line| !line.is_empty())
                .collect_vec()
        })
        .collect_vec();
    // wrong or missing related cards of the japanese site
    for (number, wrong, missing) in RELATED_CARDS_CORRECTIONS {
        if *number != qna.qna_number || language != Language::Japanese {
            continue;
        }
        if !wrong.iter().any(|card| relations.iter().any(|r| r == card))
            && missing
                .iter()
                .all(|card| relations.iter().any(|r| r == card))
        {
            eprintln!("Warning: {number}: related cards correction no longer applies");
        }
        relations.retain(|r| !wrong.contains(&r.as_str()));
        relations.extend(missing.iter().map(|card| card.to_string()));
    }
    relations.sort();
    relations.dedup();
    qna.referenced_cards = relations;
}

/// Converts the date of a Q&A to YYYY-MM-DD, from the japanese (2025.06.11) or english
/// (November 13, 2026) site.
fn parse_date(date: &str) -> Option<String> {
    if let Some((year, month, day)) = date.split('.').collect_tuple() {
        return Some(format!("{year}-{month}-{day}"));
    }

    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let (month, day, year) = date
        .split([' ', ','])
        .filter(|s| !s.is_empty())
        .collect_tuple()?;
    let month = MONTHS.iter().position(|m| *m == month)? + 1;
    let day: u32 = day.parse().ok()?;
    let year: u32 = year.parse().ok()?;
    Some(format!("{year}-{month:02}-{day:02}"))
}

/// Fixes the japanese text of a Q&A: card names in 〈〉 right after their card number, e.g.
/// hBP07-092（アーカイブパソコン〉 or hBP01-023 〈ときのそら〉 -> hBP07-092〈アーカイブパソコン〉
fn fix_japanese_text(text: &str) -> String {
    static CARD_NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(h[A-Z]{1,4}\d*-\d+) ?[（〈]([^〈〉（）\n]+)〉").unwrap());
    CARD_NAME.replace_all(text, "$1〈$2〉").into_owned()
}

/// Fixes the english page before it is parsed: some card names are written as html tags (e.g.
/// `<Amane Kanata>`), which hides them. Real tags are lowercase.
fn fix_english_html(content: &str) -> String {
    static NAME_TAG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"<([A-Z][^<>="/]*)>"#).unwrap());
    NAME_TAG.replace_all(content, "〈$1〉").into_owned()
}

/// Fixes the english text of a Q&A, to match the terms of the cards and the style of the most
/// recent english Q&As.
fn fix_english_text(text: &str) -> String {
    // 〈Amane Kanata） -> 〈Amane Kanata〉
    static MISMATCHED_BRACKET: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"〈([^〈〉）\n]*)）").unwrap());
    // hBP01-001 〈Amane Kanata〉and -> hBP01-001[Amane Kanata] and
    static CARD_NAME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(h[A-Z]{1,4}\d*-\d+) ?(?:〈([^〈〉\n]+)〉|\[([^\[\]\n]+)\])([A-Za-z0-9])?")
            .unwrap()
    });
    // my〈Hakui Koyori〉has -> my 〈Hakui Koyori〉 has
    static NAME_SPACE_BEFORE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"([A-Za-z0-9])〈").unwrap());
    static NAME_SPACE_AFTER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"〉([A-Za-z0-9])").unwrap());
    // [Hoshimachi Suisei]when -> [Hoshimachi Suisei] when (but not the card text [1/Turn]Draw)
    static BRACKET_SPACE_AFTER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\]([a-z])").unwrap());
    // the cards use "phase", e.g. performance step -> performance phase
    static STEP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(performance|main|cheer|reset|end|draw) (step)\b").unwrap()
    });
    // the cards capitalize these terms, e.g. buzz -> Buzz
    static CAPITALIZED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(buzz|debut|baton pass)\b").unwrap());
    static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[ \t]{2,}").unwrap());

    // straight quotes, like most english Q&As and cards: ‘Shining Comet’ -> 'Shining Comet'
    let text = text.trim().replace(['‘', '’'], "'");
    let text = MISMATCHED_BRACKET.replace_all(&text, "〈$1〉");
    let text = CARD_NAME.replace_all(&text, |c: &Captures| {
        let name = c.get(2).or(c.get(3)).unwrap().as_str();
        let next = c
            .get(4)
            .map(|n| format!(" {}", n.as_str()))
            .unwrap_or_default();
        format!("{}[{name}]{next}", &c[1])
    });
    let text = NAME_SPACE_BEFORE.replace_all(&text, "$1 〈");
    let text = NAME_SPACE_AFTER.replace_all(&text, "〉 $1");
    let text = BRACKET_SPACE_AFTER.replace_all(&text, "] $1");
    let text = double_quotes(&text);
    let text = STEP.replace_all(&text, |c: &Captures| {
        let phase = if c[2].starts_with('S') {
            "Phase"
        } else {
            "phase"
        };
        format!("{} {phase}", &c[1])
    });
    let text = CAPITALIZED.replace_all(&text, |c: &Captures| {
        c[1].split(' ')
            .map(|word| word[..1].to_ascii_uppercase() + &word[1..])
            .join(" ")
    });
    SPACES.replace_all(&text, " ").into_owned()
}

/// Fixes the errors of [`JAPANESE_CORRECTIONS`] and [`ENGLISH_CORRECTIONS`], whatever the source
/// of the text (official site or @ogbajoj's sheet).
pub fn correct_qnas(all_qnas: &mut QnaDatabase) {
    for (language, corrections) in [
        (Language::Japanese, JAPANESE_CORRECTIONS),
        (Language::English, ENGLISH_CORRECTIONS),
    ] {
        for (number, from, to) in corrections {
            let Some(qna) = all_qnas.get_mut(&number.to_string().into()) else {
                eprintln!("Warning: {number}: no Q&A to correct");
                continue;
            };
            correct_qna(qna, language, from, to);
        }
    }
}

/// Replaces `from` by `to` in the question and answer of the language.
fn correct_qna(qna: &mut Qna, language: Language, from: &str, to: &str) {
    let mut applied = false;
    for text in [
        qna.question.value_mut(language),
        qna.answer.value_mut(language),
    ]
    .into_iter()
    .flatten()
    {
        // a correction that adds to the wrong text is not added again to the corrected text
        if to.contains(from) && text.contains(to) {
            applied = true;
        } else if text.contains(from) {
            *text = text.replace(from, to);
            applied = true;
        } else if text.contains(to) {
            applied = true;
        }
    }
    if !applied {
        let number = &qna.qna_number;
        eprintln!("Warning: {number}: {language:?} correction no longer applies: {from:?}");
    }
}

/// Warns about the Q&As whose japanese text changed (a new ruling, or a correction) while their
/// english text stayed the same, so the english translation may be outdated. `old_qnas` is the
/// database before the import.
pub fn check_outdated_english(old_qnas: &QnaDatabase, all_qnas: &QnaDatabase) {
    for number in outdated_english(old_qnas, all_qnas) {
        let number: &str = &number;
        eprintln!("Warning: {number}: the japanese text changed, the english one may be outdated");
    }
}

fn outdated_english(old_qnas: &QnaDatabase, all_qnas: &QnaDatabase) -> Vec<QnaNumber> {
    let texts = |qna: &Qna, language| {
        (
            qna.question.value(language).clone(),
            qna.answer.value(language).clone(),
        )
    };
    all_qnas
        .iter()
        .filter(|(number, qna)| {
            // new Q&As have nothing to compare
            let Some(old_qna) = old_qnas.get(*number) else {
                return false;
            };
            let english = texts(qna, Language::English);
            english != (None, None)
                && english == texts(old_qna, Language::English)
                && texts(qna, Language::Japanese) != texts(old_qna, Language::Japanese)
        })
        .map(|(number, _)| number.clone())
        .collect()
}

/// Warns about the card numbers of the Q&As that are not in the card database, or whose name is
/// not the name of the card, e.g. hBP03-0012 or hBP01-021[First Gravity] (hBP01-021 is Tokino
/// Sora). They are fixed in [`JAPANESE_CORRECTIONS`] or [`ENGLISH_CORRECTIONS`].
pub fn check_qna_cards(all_qnas: &QnaDatabase, all_cards: &CardsDatabase) {
    for (number, language, card_number, name) in wrong_qna_cards(all_qnas, all_cards) {
        match name {
            Some(name) => eprintln!(
                "Warning: {number}: {language:?} text names {card_number} {name:?}, but it is {:?}",
                all_cards[&card_number].name.value(language)
            ),
            None => eprintln!("Warning: {number}: {card_number} is not a card"),
        }
    }
    for (number, english, japanese) in other_english_cards(all_qnas, all_cards) {
        eprintln!(
            "Warning: {number}: the english text names {english}, but the japanese text {japanese}"
        );
    }
}

/// Adds the cards of the texts of the Q&As (in both languages) to their related cards: the
/// official sites leave some out. The texts are corrected first by [`correct_qnas`].
pub fn add_referenced_cards(all_qnas: &mut QnaDatabase) {
    for qna in all_qnas.values_mut() {
        let cards = [Language::Japanese, Language::English]
            .into_iter()
            .flat_map(|language| text_card_numbers(qna, language))
            .collect_vec();
        if cards.iter().all(|card| qna.referenced_cards.contains(card)) {
            continue;
        }
        qna.referenced_cards.extend(cards);
        qna.referenced_cards.sort();
        qna.referenced_cards.dedup();
    }
}

/// The card numbers in the question and answer of the language, e.g. hBP01-001. A number that is
/// not written like a card number (e.g. hBP03-0012 or BP04-102) is left out.
fn text_card_numbers(qna: &Qna, language: Language) -> Vec<String> {
    static CARD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?:^|[^A-Za-z0-9])(h[A-Z]{1,4}\d*-\d+)").unwrap());
    [qna.question.value(language), qna.answer.value(language)]
        .into_iter()
        .flatten()
        .flat_map(|text| CARD.captures_iter(text))
        .map(|c| c[1].to_string())
        .filter(|card| card.rsplit('-').next().is_some_and(|n| n.len() == 3))
        .unique()
        .collect()
}

/// The cards of the english text that are another card of the same name in the japanese text,
/// e.g. hBP01-034 for hBP01-037 (both Aki Rosenthal): (Q&A number, english card, japanese card).
fn other_english_cards(
    all_qnas: &QnaDatabase,
    all_cards: &CardsDatabase,
) -> Vec<(String, String, String)> {
    let jp_name = |card: &str| all_cards.get(card).and_then(|c| c.name.japanese.as_deref());
    let mut other = vec![];
    for qna in all_qnas.values() {
        let japanese = text_card_numbers(qna, Language::Japanese);
        for english in text_card_numbers(qna, Language::English) {
            if japanese.contains(&english) || jp_name(&english).is_none() {
                continue;
            }
            for card in &japanese {
                if jp_name(card) == jp_name(&english) {
                    other.push((qna.qna_number.clone(), english.clone(), card.clone()));
                }
            }
        }
    }
    other
}

/// The cards of the Q&As that are not in the card database (without name), or whose name is not
/// the name of the card: (Q&A number, language, card number, name).
fn wrong_qna_cards(
    all_qnas: &QnaDatabase,
    all_cards: &CardsDatabase,
) -> Vec<(String, Language, String, Option<String>)> {
    // e.g. hBP01-001, hBP01-001〈天音かなた〉, hBP01-001[Amane Kanata] or BP04-102 (missing "h")
    static CARD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?:^|[^A-Za-z0-9])(h?[A-Z]{2,4}\d*-\d+)(?:〈([^〈〉\n]+)〉|\[([^\[\]\n]+)\])?")
            .unwrap()
    });
    // the same name, whatever its spaces, quotes or digits
    let normalize = |name: &str| {
        name.chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| match c {
                '’' => '\'',
                '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap(),
                _ => c,
            })
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };

    let mut wrong = vec![];
    for qna in all_qnas.values() {
        for card_number in &qna.referenced_cards {
            if !all_cards.contains_key(card_number) {
                wrong.push((
                    qna.qna_number.clone(),
                    Language::Japanese,
                    card_number.clone(),
                    None,
                ));
            }
        }
        for language in [Language::Japanese, Language::English] {
            for text in [qna.question.value(language), qna.answer.value(language)]
                .into_iter()
                .flatten()
            {
                for c in CARD.captures_iter(text) {
                    let card_number = c[1].to_string();
                    let name = c.get(2).or(c.get(3)).map(|n| n.as_str().to_string());
                    let wrong_card = match all_cards.get(&card_number) {
                        None => Some(None),
                        Some(card) => name
                            .filter(|name| {
                                card.name
                                    .value(language)
                                    .as_ref()
                                    .is_some_and(|n| normalize(n) != normalize(name))
                            })
                            .map(Some),
                    };
                    if let Some(name) = wrong_card {
                        let item = (qna.qna_number.clone(), language, card_number, name);
                        if !wrong.contains(&item) {
                            wrong.push(item);
                        }
                    }
                }
            }
        }
    }
    wrong
}

/// Uses double quotes for names and quoted texts, e.g. 'Squish Squish' -> "Squish Squish", like
/// the recent english Q&As. Leaves the apostrophes, e.g. 'Knight's Order of Shirogane'.
fn double_quotes(text: &str) -> String {
    let chars = text.chars().collect_vec();
    let is_open = |i: usize| {
        chars[i] == '\''
            && i.checked_sub(1)
                .is_none_or(|p| chars[p].is_whitespace() || "(〈[「\"".contains(chars[p]))
            && chars.get(i + 1).is_some_and(|n| !n.is_whitespace())
    };
    let is_close = |i: usize| {
        chars[i] == '\''
            && !chars[i - 1].is_whitespace()
            && chars
                .get(i + 1)
                .is_none_or(|n| n.is_whitespace() || ".,?!:;)〈[」\"".contains(*n))
    };

    let mut fixed = chars.clone();
    let mut i = 0;
    while i < chars.len() {
        if is_open(i)
            && let Some(close) = (i + 1..chars.len())
                .take_while(|j| chars[*j] != '\n')
                .find(|j| is_close(*j))
        {
            fixed[i] = '"';
            fixed[close] = '"';
            i = close;
        }
        i += 1;
    }
    fixed.into_iter().collect()
}

/// Errors in the japanese Q&As: (Q&A number, wrong text, correct text). A warning is shown when
/// the official site changes the text, so the correction can be removed.
const JAPANESE_CORRECTIONS: &[(&str, &str, &str)] = &[
    // hBP03-012 is Himemori Luna
    ("Q307", "hBP03-0012〈", "hBP03-012〈"),
    // the card number is missing its "h"
    ("Q565", "のBP04-102〈", "のhBP04-102〈"),
    ("Q565", "、BP04-102〈", "、hBP04-102〈"),
    ("Q587", "hBP07-40〈", "hBP07-040〈"),
    // the bloom effect 「友達がいっぱい増えたよ」 is the one of hBP05-062
    ("Q458", "hBP05-055〈常闇トワ〉", "hBP05-062〈常闇トワ〉"),
    ("Q361", "〈kotori〉", "〈Kotori〉"),
];

/// Related cards of the official site to correct: (Q&A number, wrong cards, missing cards). A
/// warning is shown when the official site corrects them, so the correction can be removed.
///
/// The cards of the text are added by [`add_referenced_cards`], so only the wrong ones need a
/// correction.
const RELATED_CARDS_CORRECTIONS: &[(&str, &[&str], &[&str])] = &[
    // the bloom effect 「友達がいっぱい増えたよ」 is the one of hBP05-062
    ("Q458", &["hBP05-055"], &[]),
    // the SP Oshi skill 「みんなで盛り上がろう！」 is the one of hBP05-007
    ("Q446", &["hBP05-002"], &[]),
    // the cards of the previous start deck (hSD10, Kikirara Vivi), not of hSD11 (Mizumiya Su)
    ("Q493", &["hSD10-007"], &[]),
    ("Q494", &["hSD10-008"], &[]),
    ("Q495", &["hSD10-009"], &[]),
    ("Q496", &["hSD10-007"], &[]),
    // [6/26] the corrected text doesn't have hBP07-044〈尾丸ポルカ〉 anymore
    ("Q682", &["hBP07-044"], &[]),
];

/// Errors in the english Q&As: (Q&A number, wrong text, correct text), in the question or the
/// answer after the fixes of [`fix_english_text`], or in the translation of @ogbajoj's sheet. A
/// warning is shown when the text changes, so the correction can be removed.
const ENGLISH_CORRECTIONS: &[(&str, &str, &str)] = &[
    // copied from the japanese site, hBP03-012 is Himemori Luna
    ("Q307", "hBP03-0012[", "hBP03-012["),
    ("Q308", "hBP03-0012[", "hBP03-012["),
    // wrong card numbers
    (
        "Q16",
        "hBP01-021[First Gravity]",
        "hSD01-021[First Gravity]",
    ),
    ("Q616", "hBP01-013[SorAZ]", "hSD01-013[SorAZ]"),
    ("Q474", "hBP03-107[Mikodanye]", "hBP05-085[Mikodanye]"),
    ("Q478", "hBP03-085[Mikodanye]", "hBP05-085[Mikodanye]"),
    // another card of the same name as in the japanese text
    (
        "Q225",
        "hBP01-034[Aki Rosenthal]",
        "hBP01-037[Aki Rosenthal]",
    ),
    (
        "Q383",
        "hBP04-024[Juufuutei Raden]",
        "hBP04-025[Juufuutei Raden]",
    ),
    (
        "Q623",
        "hSD15-005[Juufuutei Raden]",
        "hSD15-008[Juufuutei Raden]",
    ),
    // the extra "This holomem is also regarded as..." is the one of hBP03-050, not the Oshi
    (
        "Q318",
        "hBP03-004[FUWAMOCO] does",
        "hBP03-050[FUWAMOCO] does",
    ),
    (
        "Q319",
        "hBP03-004[FUWAMOCO] does",
        "hBP03-050[FUWAMOCO] does",
    ),
    (
        "Q320",
        "hBP03-004[FUWAMOCO] does",
        "hBP03-050[FUWAMOCO] does",
    ),
    (
        "Q321",
        "hBP03-004[FUWAMOCO] does",
        "hBP03-050[FUWAMOCO] does",
    ),
    (
        "Q322",
        "hBP03-004[FUWAMOCO] does",
        "hBP03-050[FUWAMOCO] does",
    ),
    (
        "Q359",
        "hBP03-004[FUWAMOCO] does",
        "hBP03-050[FUWAMOCO] does",
    ),
    // the name of the card in brackets, not quotes
    (
        "Q246",
        "hBP02-100 \"Knight's Order of Shirogane\"",
        "hBP02-100[Knight's Order of Shirogane]",
    ),
    // the name of the card
    (
        "Q103",
        "[hololive Indonesia 3rd Gen]",
        "[hololive Indonesia Gen 3]",
    ),
    // the opening quote is missing
    (
        "Q204",
        "'Swap your opponent's center holomem with 1 back holomem. '.",
        "\"Swap your opponent's center holomem with 1 back holomem.\"",
    ),
    (
        "Q227",
        "When damage is taken' means",
        "\"When damage is taken\" means",
    ),
    // it is the life of the player who asks, not of their opponent
    ("Q228", "the opponent's life gets -1", "your life gets -1"),
    ("Q228", "you get life-2", "you get Life-2"),
    // the cards are archived, as the card says
    (
        "Q247",
        "the 3 cards discarded from hand",
        "the 3 cards archived from hand",
    ),
    ("Q267", "discarding 2 cards", "archiving 2 cards"),
    ("Q530", "2 cards were discarded", "2 cards were archived"),
    // the card number is missing its "h"
    ("Q321", "BP03-050 〈FUWAMOCO〉", "hBP03-050[FUWAMOCO]"),
    ("Q364", "Ouro Kuronii", "Ouro Kronii"),
    // the cards restore HP
    ("Q193", "on standby to heal", "on standby to restore HP"),
    // the SP Oshi skill is used after the down resolution (その後ダウン処理を行い)
    (
        "Q370",
        "While resolving the down, you use",
        "After resolving the down, you use",
    ),
    // the opponent uses the Arts "Shining Comet", it doesn't attack
    (
        "Q372",
        "my opponent attacks with hBP01-081[Hoshimachi Suisei](stack with Debut, 1st holomem and hBP01-081[Hoshimachi Suisei]), and deals 180 damage.",
        "my opponent's hBP01-081[Hoshimachi Suisei] (stacked on a Debut and a 1st holomem) uses the Arts \"Shining Comet\" to deal 180 damage.",
    ),
    ("Q391", "[La+ Darkness]", "[La+ Darknesss]"),
    // the japanese rulings that changed after the translation
    // [12/11] the deck can have only 1 card left, it is archived and the effect continues
    ("Q515", "1 or less cards", "1 card"),
    (
        "Q515",
        "No, you cannot.",
        "Yes, you can. Archive the top card of your deck, then resolve the effect from \"If you archive\".",
    ),
    (
        "Q529",
        "even if I have 1 or less cards in my deck.",
        "if I have 1 card in my deck?",
    ),
    (
        "Q529",
        "Yes, you can.",
        "Yes, you can. Archive the top card of your deck, then resolve the effect from \"If archived\".",
    ),
    // [12/11] a new question about the meaning of [1/Turn]
    (
        "Q222",
        "If a card other than your Oshi holomem has \"once per turn\" ability written and there are multiple cards with same number, can only one be used per turn?",
        "What does [1/Turn] in the ability of a card mean?",
    ),
    (
        "Q222",
        "No, cards with [1/Turn] and the same card number can each use their ability once per turn.",
        "For an Oshi skill, it can only be used once per turn. For the Arts of a holomem and the like, that ability can only be resolved once per turn.",
    ),
    // revealing nothing, not only skipping other Debut holomem
    (
        "Q97",
        "can you skip revealing other Debut holomem if any?",
        "can you choose not to reveal any card?",
    ),
    (
        "Q97",
        "Yes, you can choose not to reveal as well.",
        "Yes, you can choose not to reveal any card.",
    ),
    // the reason of the ruling
    (
        "Q429",
        "No, you cannot.",
        "No, you cannot.\nA support card cannot be used if the specified card cannot be chosen and the situation would not change even if its ability took effect.",
    ),
    // the chosen center holomem is Raora Panthera
    (
        "Q498",
        "chose my center holomem.",
        "chose my center holomem 〈Raora Panthera〉.",
    ),
    // [12/22/2025] the general rules of 12/19 also resolve the "when it downs" abilities
    (
        "Q160",
        "resolve abilities triggered by \"downed\".",
        "resolve the abilities triggered by being downed or by downing a holomem.",
    ),
    // the holomem downs the opponent's holomem, in @ogbajoj's sheet
    (
        "Q686",
        "My Oshi holomem is hBP01-007 Hoshimachi Suisei, and my opponent's center holomem has hBP08-110 Takodachi attached, treating my center holomem whose original color is not blue as a holomem with all colors.\nIf I deal damage with that holomem, can I use my Oshi Skill \"Shooting Star\"?",
        "My Oshi holomem is hBP01-007 Hoshimachi Suisei and my opponent's center holomem is Ninomae Ina'nis with hBP08-110 Takodachi attached. My holomem whose original color is not blue uses an Arts and downs my opponent's holomem.\nIn this case, can I use the SP Oshi Skill \"Shooting Star\" of hBP01-007 Hoshimachi Suisei?",
    ),
    (
        "Q686",
        "Yes, you can, since the holomem dealing damage is treated as a blue holomem.",
        "Yes, you can deal the damage, since the holomem that downed your opponent's holomem is treated as a holomem with all colors.",
    ),
    // the names of the cards, in @ogbajoj's sheet
    ("Q433", "Aurani Iofifteen", "Airani Iofifteen"),
    ("Q716", "Kirara Vivi", "Kikirara Vivi"),
    (
        "Q803",
        "hBP10-087 Don't You Speak?",
        "hBP10-087 I Couldn't Say?",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dates() {
        assert_eq!(parse_date("2025.06.11"), Some("2025-06-11".into()));
        assert_eq!(parse_date("November 13, 2026"), Some("2026-11-13".into()));
        assert_eq!(parse_date("October 04, 2024"), Some("2024-10-04".into()));
        assert_eq!(parse_date("Soon"), None);
    }

    #[test]
    fn shows_names_written_as_tags() {
        assert_eq!(
            fix_english_html(
                r#"<br><font color="red">Even if hBP01-009 <Amane Kanata> has</font>"#
            ),
            r#"<br><font color="red">Even if hBP01-009 〈Amane Kanata〉 has</font>"#
        );
    }

    #[test]
    fn fixes_card_names() {
        assert_eq!(
            fix_english_text("hBP01-001 〈Amane Kanata）'s skill on 〈Tokino Sora〉"),
            "hBP01-001[Amane Kanata]'s skill on 〈Tokino Sora〉"
        );
        assert_eq!(
            fix_english_text("hSD01-013〈SorAZ〉 and hBP07-106 [Pigeotaurus]"),
            "hSD01-013[SorAZ] and hBP07-106[Pigeotaurus]"
        );
        // the wide brackets were used as spaces
        assert_eq!(
            fix_english_text("hBP04-001〈Hakui Koyori〉and my〈Hakui Koyori〉has [1/Turn]Draw"),
            "hBP04-001[Hakui Koyori] and my 〈Hakui Koyori〉 has [1/Turn]Draw"
        );
    }

    #[test]
    fn uses_double_quotes() {
        assert_eq!(
            fix_english_text(
                "Oshi skill 'Squish Squish' on opponent's holomem with 'Knight's Order of Shirogane'."
            ),
            r#"Oshi skill "Squish Squish" on opponent's holomem with "Knight's Order of Shirogane"."#
        );
        assert_eq!(
            fix_english_text("the extra 'This holomem is also regarded as 〈AZKi〉'?"),
            r#"the extra "This holomem is also regarded as 〈AZKi〉"?"#
        );
    }

    #[test]
    fn uses_card_terms() {
        assert_eq!(
            fix_english_text("during the performance step, the buzz holomem and  debut"),
            "during the performance phase, the Buzz holomem and Debut"
        );
        assert_eq!(
            fix_english_text("declare baton pass with [Sakura Miko]when"),
            "declare Baton Pass with [Sakura Miko] when"
        );
    }

    #[test]
    fn uses_straight_quotes() {
        assert_eq!(
            fix_english_text("Arts ‘Shining Comet’ of Murasaki Shion’s Magic Wand"),
            r#"Arts "Shining Comet" of Murasaki Shion's Magic Wand"#
        );
    }

    #[test]
    fn fixes_japanese_card_names() {
        assert_eq!(
            fix_japanese_text("hBP07-092（アーカイブパソコン〉とhBP01-023 〈ときのそら〉"),
            "hBP07-092〈アーカイブパソコン〉とhBP01-023〈ときのそら〉"
        );
    }

    #[test]
    fn finds_wrong_cards() {
        use hocg_fan_sim_assets_model::{Card, Localized};

        let card = |number: &str, jp: &str, en: &str| {
            let card = Card {
                card_number: number.into(),
                name: Localized::both(jp.into(), en.into()),
                ..Default::default()
            };
            (number.to_string(), card)
        };
        let all_cards: CardsDatabase = [
            card("hBP01-021", "ときのそら", "Tokino Sora"),
            card("hBP03-033", "赤井はあと", "Akai\u{a0}Haato"),
            card("hSD01-021", "First Gravity", "First Gravity"),
        ]
        .into_iter()
        .collect();
        let qna = Qna {
            qna_number: "Q1".into(),
            question: Localized::both(
                "hSD01-021〈First Gravity〉とhBP03-0012〈姫森ルーナ〉".into(),
                "hBP01-021[First Gravity] and hBP03-033[Akai Haato]".into(),
            ),
            referenced_cards: vec!["hSD01-021".into(), "hBP05-055".into()],
            ..Default::default()
        };
        let all_qnas: QnaDatabase = [("Q1".to_string().into(), qna)].into_iter().collect();

        assert_eq!(
            wrong_qna_cards(&all_qnas, &all_cards),
            vec![
                ("Q1".into(), Language::Japanese, "hBP05-055".into(), None),
                ("Q1".into(), Language::Japanese, "hBP03-0012".into(), None),
                (
                    "Q1".into(),
                    Language::English,
                    "hBP01-021".into(),
                    Some("First Gravity".into())
                ),
            ]
        );
    }

    #[test]
    fn adds_the_cards_of_the_texts() {
        use hocg_fan_sim_assets_model::Localized;

        let qna = Qna {
            qna_number: "Q1".into(),
            question: Localized::both(
                "hBP01-037〈アキ・ローゼンタール〉とhBP03-0012〈姫森ルーナ〉、BP04-102".into(),
                "hBP01-037[Aki Rosenthal] and hBP01-114[Stone Axe]".into(),
            ),
            referenced_cards: vec!["hBP01-037".into()],
            ..Default::default()
        };
        let mut all_qnas: QnaDatabase = [("Q1".to_string().into(), qna)].into_iter().collect();
        add_referenced_cards(&mut all_qnas);
        assert_eq!(
            all_qnas.values().next().unwrap().referenced_cards,
            vec!["hBP01-037".to_string(), "hBP01-114".into()]
        );
    }

    #[test]
    fn finds_other_english_cards() {
        use hocg_fan_sim_assets_model::{Card, Localized};

        let card = |number: &str, jp: &str| {
            let card = Card {
                card_number: number.into(),
                name: Localized::jp(jp.into()),
                ..Default::default()
            };
            (number.to_string(), card)
        };
        let all_cards: CardsDatabase = [
            card("hBP01-034", "アキ・ローゼンタール"),
            card("hBP01-037", "アキ・ローゼンタール"),
            card("hBP01-114", "石の斧"),
        ]
        .into_iter()
        .collect();
        let qna = Qna {
            qna_number: "Q225".into(),
            question: Localized::both(
                "hBP01-114〈石の斧〉が付いているhBP01-037〈アキ・ローゼンタール〉".into(),
                "hBP01-034[Aki Rosenthal] with hBP01-114[Stone Axe]".into(),
            ),
            ..Default::default()
        };
        let all_qnas: QnaDatabase = [("Q225".to_string().into(), qna)].into_iter().collect();
        assert_eq!(
            other_english_cards(&all_qnas, &all_cards),
            vec![("Q225".into(), "hBP01-034".into(), "hBP01-037".into())]
        );
    }

    #[test]
    fn corrects_once() {
        use hocg_fan_sim_assets_model::Localized;

        let mut qna = Qna {
            qna_number: "Q429".into(),
            answer: Localized::both("いいえ、できません。".into(), "No, you cannot.".into()),
            ..Default::default()
        };
        // the correction adds to the wrong text, it is not added again to the corrected one
        for _ in 0..2 {
            correct_qna(
                &mut qna,
                Language::English,
                "No, you cannot.",
                "No, you cannot.\nA reason.",
            );
        }
        assert_eq!(
            qna.answer.english.as_deref(),
            Some("No, you cannot.\nA reason.")
        );

        // the correct card number can already be in the text
        let mut qna = Qna {
            qna_number: "Q587".into(),
            question: Localized::jp("hBP07-040〈赤井はあと〉とhBP07-40〈赤井はあと〉".into()),
            ..Default::default()
        };
        correct_qna(&mut qna, Language::Japanese, "hBP07-40〈", "hBP07-040〈");
        assert_eq!(
            qna.question.japanese.as_deref(),
            Some("hBP07-040〈赤井はあと〉とhBP07-040〈赤井はあと〉")
        );
    }

    #[test]
    fn finds_outdated_english() {
        use hocg_fan_sim_assets_model::Localized;

        let qna = |number: &str, jp: &str, en: Option<&str>| {
            let qna = Qna {
                qna_number: number.into(),
                answer: Localized {
                    japanese: Some(jp.into()),
                    english: en.map(Into::into),
                },
                ..Default::default()
            };
            (number.to_string().into(), qna)
        };
        let old_qnas: QnaDatabase = [
            qna("Q1", "いいえ", Some("No")),
            qna("Q2", "いいえ", Some("No")),
            qna("Q3", "いいえ", None),
            qna("Q4", "いいえ", Some("No")),
        ]
        .into_iter()
        .collect();
        let all_qnas: QnaDatabase = [
            // the japanese ruling changed, the english one didn't
            qna("Q1", "はい", Some("No")),
            // both changed
            qna("Q2", "はい", Some("Yes")),
            // not translated
            qna("Q3", "はい", None),
            // nothing changed
            qna("Q4", "いいえ", Some("No")),
            // new
            qna("Q5", "はい", Some("Yes")),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            outdated_english(&old_qnas, &all_qnas),
            vec!["Q1".to_string().into()]
        );
    }
}
