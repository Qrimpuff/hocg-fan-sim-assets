use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
    time::Duration,
};

use crate::img_hash::{ImageGrids, dist_hash, to_image_hash};
use hocg_fan_sim_assets_model::{CardIllustration, CardRarity, CardsDatabase, Language};
use image::DynamicImage;
use indexmap::IndexMap;
use itertools::Itertools;
use parking_lot::{Condvar, Mutex, RwLock};
use rayon::iter::{IntoParallelIterator, ParallelBridge, ParallelIterator};
use reqwest::Url;
use scraper::{Html, Selector};
use serde_json::Value;

use crate::{DEBUG, PriceCheckMode, http_client, utils::SharedImageMatches, warn_skipped};

const YUYUTEI_SELL_URL_ROOT: &str = "https://yuyu-tei.jp/sell";

/// Yuyutei listings that the image comparison assigns to the wrong illustration,
/// with the Japanese image of the right one.
const FIXED_YUYUTEI_LISTINGS: &[(&str, &str)] = &[
    // the promo with the skull pose, too close to the other promo in the thumbnail
    ("/hocg/card/promo-hbp10/10019", "hPR/hBP02-028_P_2.webp"),
];

pub fn yuyutei(all_cards: &mut CardsDatabase, mode: PriceCheckMode, grids: &ImageGrids) {
    println!(
        "Scraping Yuyutei urls... ({})",
        if mode == PriceCheckMode::Images {
            "comparing images"
        } else {
            "quick"
        }
    );

    let scraperapi_key = std::env::var("SCRAPERAPI_API_KEY").ok();
    if scraperapi_key.is_some() {
        println!("using scraperapi.com");
    }

    // handle multiple pages (one page is 600 cards)
    // could be slow when there are multiple pages
    // Process pages in parallel
    let urls = Arc::new(RwLock::new(IndexMap::new()));
    let max_page = Arc::new((Mutex::new(0), Condvar::new()));
    let failed_pages = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let _ = (1..)
        .par_bridge()
        .map({
            let urls = urls.clone();
            let max_page = max_page.clone();
            let failed_pages = failed_pages.clone();
            move |page| {
                // wait for the max page to be set
                if page > 1 {
                    let mut max_page_lock = max_page.0.lock();
                    if *max_page_lock == 0 {
                        max_page
                            .1
                            .wait_for(&mut max_page_lock, Duration::from_secs(600));
                    } else {
                        max_page.1.notify_all();
                    }

                    if page > *max_page_lock {
                        return None;
                    }
                }

                let unblock_workers = || {
                    // Avoid a long wait on other workers if the first page fails
                    // or pagination metadata is missing.
                    if page == 1 {
                        let mut max_page_lock = max_page.0.lock();
                        if *max_page_lock == 0 {
                            *max_page_lock = 1;
                        }
                    }
                    max_page.1.notify_all();
                };

                let mut url = Url::parse("https://yuyu-tei.jp/sell/hocg/s/search").unwrap();
                url.query_pairs_mut()
                    .append_pair("search_word", "h") // every card number starts with "h"
                    .append_pair("page", page.to_string().as_str());
                let resp = match if let Some(scraperapi_key) = &scraperapi_key {
                    http_client()
                        .get("https://api.scraperapi.com/")
                        .query(&[
                            ("api_key", scraperapi_key.as_str()),
                            ("url", url.as_str()),
                            ("session_number", "123"),
                        ])
                        .send()
                } else {
                    http_client().get(url.clone()).send()
                } {
                    Ok(resp) => resp,
                    Err(err) => {
                        eprintln!("WARNING: Failed to fetch Yuyutei page {page}: {err}");
                        failed_pages.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        unblock_workers();
                        return Some(());
                    }
                };

                let content = match resp.text() {
                    Ok(content) => content,
                    Err(err) => {
                        eprintln!("WARNING: Failed to read Yuyutei page {page}: {err}");
                        failed_pages.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        unblock_workers();
                        return Some(());
                    }
                };
                // println!("{content}");

                let document = Html::parse_document(&content);
                let card_lists = Selector::parse("#card-list3").unwrap();
                let rarity_select = Selector::parse("h3 span").unwrap();
                let cards_select = Selector::parse(".card-product").unwrap();
                let number_select = Selector::parse("span").unwrap();
                let name_select = Selector::parse("h4").unwrap();
                let url_select = Selector::parse("a").unwrap();
                let img_select = Selector::parse("img").unwrap();
                let max_page_select =
                    Selector::parse(".pagination li:nth-last-child(2) a").unwrap();

                if let Some(max) = document.select(&max_page_select).next()
                    && let Ok(max_page_num) = max.text().collect::<String>().parse()
                {
                    *max_page.0.lock() = max_page_num;
                }

                // If page count is unavailable (or failed to parse), at least unblock workers.
                unblock_workers();

                for card_list in document.select(&card_lists) {
                    let rarity: String = card_list
                        .select(&rarity_select)
                        .next()
                        .unwrap()
                        .text()
                        .collect();
                    for card in card_list.select(&cards_select) {
                        let number: String =
                            card.select(&number_select).next().unwrap().text().collect();
                        let name: String =
                            card.select(&name_select).next().unwrap().text().collect();
                        let url_section = card.select(&url_select).next().unwrap();
                        let img_src = url_section.select(&img_select).next().unwrap().attr("src");
                        let url = url_section.attr("href");

                        if let (Some(url), Some(img_src)) = (url, img_src) {
                            // group them by url
                            urls.write()
                                .entry(url.trim_start_matches(YUYUTEI_SELL_URL_ROOT).to_owned())
                                .or_insert((number, rarity.clone(), img_src.to_string(), name));
                        }
                    }
                }

                let max_page_num = *max_page.0.lock();
                println!("Page {page}/{max_page_num} done");
                (page < max_page_num).then_some(())
            }
        })
        .while_some()
        .max(); // Need this to drive the iterator

    let urls = Arc::try_unwrap(urls).unwrap().into_inner();
    println!("Found {} Yuyutei urls...", urls.len());
    // images mode starts over from the urls: not with some of them missing
    let failed_pages = failed_pages.load(std::sync::atomic::Ordering::Relaxed);
    if failed_pages > 0 {
        if mode == PriceCheckMode::Images {
            warn_skipped(&format!(
                "{failed_pages} Yuyutei pages couldn't be read, keeping all the urls"
            ));
            return;
        }
        warn_skipped(&format!(
            "{failed_pages} Yuyutei pages skipped, their cards keep their urls"
        ));
    }
    // println!("BEFORE: {urls:#?}");

    // swap keys and values
    let mut urls: HashMap<_, Vec<_>> = urls.into_iter().fold(HashMap::new(), |mut map, (k, v)| {
        // key: (number, rarity), value: (url, img_path, name)
        map.entry((v.0, v.1)).or_default().push((k, v.2, v.3));
        map
    });

    // remove existing urls
    let mut url_skipped = 0;
    let mut existing_urls: HashMap<String, BTreeSet<String>> = HashMap::new();
    if mode == PriceCheckMode::Quick {
        for card in all_cards
            .values_mut()
            .flat_map(|cs| cs.illustrations.iter_mut())
            .filter(|c| c.yuyutei_sell_paths.is_some())
        {
            if let Some(yuyutei_sell_paths) = &card.yuyutei_sell_paths {
                let Some(urls) = urls.get_mut(&(card.card_number.clone(), card.rarity.to_string()))
                else {
                    continue;
                };
                for yuyutei_path in yuyutei_sell_paths {
                    if let Some(pos) = urls.iter().position(|(url, _, _)| url == yuyutei_path) {
                        urls.remove(pos);
                        url_skipped += 1;
                    }
                    // group by image, some entries are duplicated, like hSD01-016
                    if let Some(img_path) = card.img_path.japanese.as_deref() {
                        existing_urls
                            .entry(img_path.into())
                            .or_default()
                            .insert(yuyutei_path.clone());
                    }
                }
            }
        }
    }

    // warn if there are some card with same number and rarity
    for ((number, rarity), urls) in &urls {
        if urls.len() > 1 {
            println!("WARNING: {number} ({rarity}) has multiple urls: {urls:#?}");
        }
    }

    // add the remaining urls
    let existing_urls = Arc::new(RwLock::new(existing_urls));
    let urls = Arc::new(RwLock::new(urls));
    let url_count = Arc::new(Mutex::new(0));
    all_cards.values_mut().par_bridge().for_each(|card| {
        // in quick mode: first come first served. ideal for updating new cards as they are added to the database
        if mode == PriceCheckMode::Quick {
            let illustrations = card
                .illustrations
                .iter_mut()
                .filter(|c| c.img_path.japanese.is_some())
                .filter(|c| c.yuyutei_sell_paths.is_none())
                .collect_vec();

            for illustration in illustrations {
                // first, look for same image
                if let Some(yuyutei_sell_paths) = existing_urls.read().get(
                    illustration
                        .img_path
                        .japanese
                        .as_deref()
                        .unwrap_or_default(),
                ) {
                    illustration.yuyutei_sell_paths = Some(yuyutei_sell_paths.clone());
                } else if let Some(urls) = urls.write().get_mut(&(
                    illustration.card_number.clone(),
                    illustration.rarity.to_string(),
                )) {
                    // use the first url, preferably from the set of the illustration
                    if !urls.is_empty() {
                        let index = urls
                            .iter()
                            .position(|(url, _, _)| yuyutei_listing_of(url, illustration))
                            .unwrap_or(0);
                        let (url, _, _) = urls.swap_remove(index);
                        illustration.yuyutei_sell_paths = Some([url.to_owned()].into());
                        // group by image, some entries are duplicated
                        if let Some(img_path) = illustration.img_path.japanese.as_deref() {
                            existing_urls
                                .write()
                                .entry(img_path.into())
                                .or_default()
                                .insert(url.to_owned());
                        }
                        *url_count.lock() += 1;
                    }
                }
            }
        // in images mode: find the best match. ideal to fix any issues from quick mode
        } else if mode == PriceCheckMode::Images {
            // clear any existing url
            for c in &mut card.illustrations {
                c.yuyutei_sell_paths = None;
            }

            let rarities = card
                .illustrations
                .iter_mut()
                .filter(|c| c.img_path.japanese.is_some())
                .map(|c| Arc::new(Mutex::new(c)))
                .into_group_map_by(|c| c.lock().rarity.to_string());

            rarities
                .into_par_iter()
                .for_each(|(rarity, mut illustrations)| {
                    if let Some(urls) = urls.write().get_mut(&(card.card_number.clone(), rarity)) {
                        // nothing to match
                        if urls.is_empty() || illustrations.is_empty() {
                            return;
                        }

                        // only one possible match
                        if urls.len() == 1 && illustrations.len() == 1 {
                            let (url, _, _) = urls.swap_remove(0);
                            let illust = illustrations.swap_remove(0);
                            illust.lock().yuyutei_sell_paths = Some([url.to_owned()].into());
                            *url_count.lock() += 1;
                            return;
                        }

                        // find the best match, otherwise
                        println!();
                        let images: Vec<_> = urls
                            // not in parallel: the lock is held, and a rayon thread that waits here
                            // can start another card, which deadlocks on the same lock
                            .iter()
                            .filter_map(|(url, img_path, _)| {
                                // skip "Now Printing" images
                                if img_path.contains("noimage") {
                                    return None;
                                }

                                // download the image
                                println!("Checking Yuyutei image: {img_path}");
                                let resp = http_client()
                                    .get(img_path)
                                    .send()
                                    .map_err(|e| {
                                        eprintln!("Failed to download image: {img_path} {e:?}")
                                    })
                                    .ok()?;
                                if resp.status() != 200 {
                                    if DEBUG {
                                        eprintln!(
                                            "Failed to download image (status: {}) : {img_path}",
                                            resp.status()
                                        );
                                    }
                                    return None;
                                }
                                let yuyutei_img = resp
                                    .bytes()
                                    .ok()
                                    .and_then(|bytes| image::load_from_memory(&bytes).ok())
                                    .or_else(|| {
                                        eprintln!("Failed to read image: {img_path}");
                                        None
                                    })?;
                                Some((url.clone(), yuyutei_img))
                            })
                            .collect();

                        let mut dists: Vec<_> = images
                            .into_iter()
                            .cartesian_product(illustrations.iter())
                            .map(|((url, yuyutei_img), illust)| {
                                let dist = dist_yuyutei_image(&illust.lock(), yuyutei_img);

                                (url, illust, dist)
                            })
                            .collect();

                        // a listing goes to the illustrations of its set when there are some
                        // (e.g. heb01 and hEB01), the image is not enough to tell apart reprints
                        // with a different art. promos and other listings use the image only
                        let urls_with_set: BTreeSet<_> = dists
                            .iter()
                            .filter(|(url, illust, _)| yuyutei_listing_of(url, &illust.lock()))
                            .map(|(url, _, _)| url.clone())
                            .collect();
                        dists.retain(|(url, illust, _)| {
                            !urls_with_set.contains(url) || yuyutei_listing_of(url, &illust.lock())
                        });

                        // sort by best dist, then update the url
                        dists.sort_by_key(|d| {
                            (
                                d.2,
                                d.1.lock()
                                    .manage_id
                                    .japanese
                                    .iter()
                                    .flatten()
                                    .copied()
                                    .next()
                                    .unwrap_or(u32::MAX),
                            )
                        });

                        // modify the cards here, to avoid borrowing issue
                        // to handle multiple cards with the same image
                        let mut matches = SharedImageMatches::new(grids);
                        for (url, illust, dist) in dists {
                            let mut illust = illust.lock();
                            if matches.accept(url.clone(), &illust, dist) {
                                illust
                                    .yuyutei_sell_paths
                                    .get_or_insert_default()
                                    .insert(url.to_owned());
                                urls.retain(|(p, _, _)| *p != url);
                                *url_count.lock() += 1;

                                if DEBUG {
                                    // println!(
                                    //     "Updated card {:?} -> manage_id: {}, yuyutei paths: {} ({})",
                                    //     illust.card_number,
                                    //     illust.manage_id.unwrap(),
                                    //     illust.yuyutei_sell_paths.as_ref().unwrap().first().unwrap(),
                                    //     dist
                                    // );
                                }
                            }
                        }
                    }
                });
        }
    });

    // remove empty urls
    let mut urls = Arc::try_unwrap(urls).unwrap().into_inner();
    urls.retain(|_, paths| !paths.is_empty());
    // println!("AFTER: {urls:#?}");

    let url_count = *url_count.lock();
    println!("{url_count} Yuyutei urls updated ({url_skipped} skipped)");
    for ((number, rare), urls) in urls {
        for (url, _, _) in urls {
            println!("NO MATCH: [{number}, {rare}] - {url}");
        }
    }
}

/// Whether a Yuyutei listing should go to this illustration rather than another one of
/// the same rarity: a fixed listing goes to its image, others to the illustrations of
/// their set.
fn yuyutei_listing_of(url: &str, illust: &CardIllustration) -> bool {
    match FIXED_YUYUTEI_LISTINGS
        .iter()
        .find(|(fixed, _)| *fixed == url)
    {
        Some((_, img_path)) => illust.img_path.japanese.as_deref() == Some(*img_path),
        None => same_yuyutei_set(url, illust),
    }
}

/// Whether a Yuyutei listing (e.g. "/hocg/card/heb01/10099") is from the set of the
/// illustration's image folder (e.g. "hEB01/hBP01-081_UR_02.webp").
fn same_yuyutei_set(url: &str, illust: &CardIllustration) -> bool {
    let set = url.trim_matches('/').split('/').nth(2);
    let folder = illust
        .img_path
        .japanese
        .as_deref()
        .and_then(|path| path.split('/').next());
    set.zip(folder)
        .is_some_and(|(set, folder)| set.eq_ignore_ascii_case(folder))
}

fn dist_yuyutei_image(card: &CardIllustration, yuyutei_img: DynamicImage) -> u64 {
    // compare the image to the card
    println!(
        "Checking Card image: {}",
        card.img_path.japanese.as_deref().unwrap_or_default()
    );

    let h1 = to_image_hash(&yuyutei_img.into_rgb8(), Some(Language::Japanese));
    let h2 = &card.img_hash;

    let dist = dist_hash(&h1, h2);

    if DEBUG {
        println!("Yuyutei hash: {h1}");
        println!("Card hash: {h2}");
        println!("Distance: {dist}");
    }

    dist
}

#[derive(serde::Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
struct TcgPlayerProduct {
    product_id: u32,
    name: String,
    image_url: String,
    extended_data: Vec<Value>,
    #[serde(skip)]
    group_name: String,
}

impl TcgPlayerProduct {
    pub fn fix_product(&mut self) {
        // Tokino Sora (SR) (hSD01-006) - Blooming Radiance (BP01E)
        if self.product_id == 647463 {
            self.set_card_number("hSD01-006");
        }

        // Yellow Cheer (C) - Elite Spark (HBP03E)
        if self.product_id == 670487 {
            self.set_card_number("hY06-001");
        }

        // The "Rarity" of promos is unreliable, e.g. "Uncommon" for 671615 Shirakami Fubuki (P)
        // (hBP02-011) or "Common" for 717544 Mori Calliope (P) (hBP06-057) (Alternate Art).
        // The name and the group are not: "(P)" or the promos group.
        if self.is_promo() {
            self.set_rarity("Promo");
        }
    }

    /// A promo, from its name e.g. "Lu-knights (P) (hBP03-105)" or its group
    /// "hololive OFFICIAL CARD GAME Promos". Some promos are in other groups, like
    /// "Oozora Subaru (P) (hBP04-068) (Alternate Art)" in "Curious Universe".
    fn is_promo(&self) -> bool {
        self.name.contains("(P)") || self.group_name.to_lowercase().contains("promos")
    }

    fn set_card_number(&mut self, number: &str) {
        if let Some(ed) = self
            .extended_data
            .iter_mut()
            .find(|ed| ed["name"] == "Number")
        {
            ed["value"] = Value::String(number.into());
        }
    }

    fn set_rarity(&mut self, rarity: &str) {
        if let Some(ed) = self
            .extended_data
            .iter_mut()
            .find(|ed| ed["name"] == "Rarity")
        {
            ed["value"] = Value::String(rarity.into());
        }
    }
}

pub fn tcgplayer(all_cards: &mut CardsDatabase, mode: PriceCheckMode, grids: &ImageGrids) {
    println!(
        "Scraping TCGplayer product ids... ({})",
        if mode == PriceCheckMode::Images {
            "comparing images"
        } else {
            "quick"
        }
    );

    const HOCG_CATEGORY_ID: &str = "87";

    println!("Fetching TCGplayer groups...");
    let groups_url = format!("https://tcgcsv.com/tcgplayer/{HOCG_CATEGORY_ID}/groups");
    let all_groups = match fetch_results(&groups_url) {
        Ok(groups) => groups,
        Err(error) => {
            warn_skipped(&format!(
                "cannot retrieve the TCGplayer groups, keeping the product ids: {error}"
            ));
            return;
        }
    };
    println!("Found {} TCGplayer groups.", all_groups.len());

    let mut product_ids = IndexMap::new();
    let mut failed_groups = 0;
    for group in &all_groups {
        let group_name = group["name"].as_str().unwrap_or("Unknown Group");
        let Some(group_id) = group["groupId"].as_u64() else {
            eprintln!("Warning: TCGplayer group {group_name} without id, skipped");
            failed_groups += 1;
            continue;
        };
        println!("Processing group: {group_name}");

        // Fetch products
        let products_url =
            format!("https://tcgcsv.com/tcgplayer/{HOCG_CATEGORY_ID}/{group_id}/products");
        let products = match fetch_results(&products_url) {
            Ok(products) => products,
            Err(error) => {
                // its cards keep their product ids
                eprintln!("Warning: TCGplayer group {group_name} skipped: {error}");
                failed_groups += 1;
                continue;
            }
        };
        for product in &products {
            let Ok(mut product): Result<TcgPlayerProduct, _> =
                serde_json::from_value(product.clone()).inspect_err(|e| {
                    println!("Failed to parse product: {e}");
                })
            else {
                continue;
            };
            if product.extended_data.is_empty() {
                // skip booster boxes and other products without extended data
                continue;
            }
            product.group_name = group_name.to_string();

            // fix known issues
            product.fix_product();

            let card_number = product
                .extended_data
                .iter()
                .find(|ed| ed["name"] == "Number")
                .and_then(|ed| ed["value"].as_str())
                .unwrap_or("Unknown Number");
            let rarity = product
                .extended_data
                .iter()
                .find(|ed| ed["name"] == "Rarity")
                .and_then(|ed| ed["value"].as_str())
                .map(|r| match r.to_lowercase().as_str() {
                    "common" => "C",
                    "uncommon" => "U",
                    "rare" => "R",
                    "double rare" => "RR",
                    "oshi common" => "OC",
                    "oshi super rare" => "OSR",
                    "special" => "S",
                    "super rare" => "SR",
                    "special yell" => "SY",
                    "ultra rare" => "UR",
                    "holomem rare" => "HR",
                    "oshi ultra rare" => "OUR",
                    "secret rare" => "SEC",
                    "promo" => "P",
                    _ => r,
                })
                .unwrap_or("Unknown Rarity");
            if DEBUG {
                println!(
                    "  Product: {} - {} - {} - {}",
                    product.product_id, product.name, card_number, rarity
                );
            }

            product_ids.entry(product.product_id).or_insert((
                card_number.to_string(),
                rarity.to_string(),
                product.image_url.to_string(),
            ));
        }
    }

    println!("Found {} TCGplayer products...", product_ids.len());
    // images mode starts over from the products: not with some of them missing
    if failed_groups > 0 {
        if mode == PriceCheckMode::Images {
            warn_skipped(&format!(
                "{failed_groups} TCGplayer groups couldn't be read, keeping all the product ids"
            ));
            return;
        }
        warn_skipped(&format!(
            "{failed_groups} TCGplayer groups skipped, their cards keep their product ids"
        ));
    }

    let mut product_ids_skipped = 0;

    // println!("BEFORE: {urls:#?}");
    // remove existing product ids
    let mut existing_ids: HashMap<String, BTreeSet<u32>> = HashMap::new();
    if mode == PriceCheckMode::Quick {
        for card in all_cards
            .values_mut()
            .flat_map(|cs| cs.illustrations.iter_mut())
            .filter(|c| c.tcgplayer_product_ids.is_some())
        {
            // drop the products of another rarity, e.g. a promo on the uncommon,
            // they go back to the products to match
            let (card_number, card_rarity) = (card.card_number.clone(), card.rarity.clone());
            if let Some(tcgplayer_product_ids) = card.tcgplayer_product_ids.as_mut() {
                tcgplayer_product_ids.retain(|id| {
                    let other = product_ids.get(id).is_some_and(|(number, rarity, _)| {
                        is_other_printing(&card_number, &card_rarity, number, rarity)
                    });
                    if other {
                        println!(
                            "Removing TCGplayer product {id} from {card_number} ({card_rarity}): it is {:?}",
                            product_ids.get(id).map(|(n, r, _)| (n, r))
                        );
                    }
                    !other
                });
                card.tcgplayer_product_ids.take_if(|ids| ids.is_empty());
            }
            if let Some(tcgplayer_product_ids) = &card.tcgplayer_product_ids {
                for tcgplayer_product_id in tcgplayer_product_ids {
                    if product_ids.shift_remove(tcgplayer_product_id).is_some() {
                        product_ids_skipped += 1;
                    }
                    // group by image, some entries are duplicated, like hSD01-016
                    if let Some(img_path) = card.img_path.english.as_deref() {
                        existing_ids
                            .entry(img_path.into())
                            .or_default()
                            .insert(*tcgplayer_product_id);
                    }
                }
            }
        }
    }

    // swap keys and values
    let product_ids: HashMap<_, Vec<_>> =
        product_ids
            .into_iter()
            .fold(HashMap::new(), |mut map, (k, v)| {
                // key: (number, rarity), value: (product_id, img_path)
                map.entry((v.0, v.1)).or_default().push((k, v.2));
                map
            });

    // warn if there are some card with same number and rarity
    for ((number, rarity), urls) in &product_ids {
        if urls.len() > 1 {
            println!("WARNING: {number} ({rarity}) has multiple urls: {urls:#?}");
        }
    }

    // add the remaining urls
    let existing_ids = Arc::new(RwLock::new(existing_ids));
    let product_ids = Arc::new(RwLock::new(product_ids));
    let product_ids_count = Arc::new(Mutex::new(0));
    all_cards.values_mut().par_bridge().for_each(|card| {
        // in quick mode: first come first served. ideal for updating new cards as they are added to the database
        if mode == PriceCheckMode::Quick {
            let illustrations = card
                .illustrations
                .iter_mut()
                .filter(|c| c.img_path.english.is_some())
                .filter(|c| c.tcgplayer_product_ids.is_none())
                .collect_vec();

            for illustration in illustrations {
                // first, look for same image
                if let Some(tcgplayer_product_ids) = existing_ids
                    .read()
                    .get(illustration.img_path.english.as_deref().unwrap_or_default())
                {
                    illustration.tcgplayer_product_ids = Some(tcgplayer_product_ids.clone());
                } else if let Some(product_ids) = product_ids.write().get_mut(&(
                    illustration.card_number.clone(),
                    illustration.rarity.to_string(),
                )) {
                    // use the first url
                    if !product_ids.is_empty() {
                        let (product_id, _) = product_ids.swap_remove(0);
                        illustration.tcgplayer_product_ids = Some([product_id].into());
                        // group by image, some entries are duplicated
                        if let Some(img_path) = illustration.img_path.english.as_deref() {
                            existing_ids
                                .write()
                                .entry(img_path.into())
                                .or_default()
                                .insert(product_id);
                            *product_ids_count.lock() += 1;
                        }
                    }
                }
            }
        // in images mode: find the best match. ideal to fix any issues from quick mode
        } else if mode == PriceCheckMode::Images {
            // clear any existing url
            for c in &mut card.illustrations {
                c.tcgplayer_product_ids = None;
            }

            let rarities = card
                .illustrations
                .iter_mut()
                .filter(|c| c.img_path.english.is_some())
                .map(|c| Arc::new(Mutex::new(c)))
                .into_group_map_by(|c| c.lock().rarity.to_string());

            rarities
                .into_par_iter()
                .for_each(|(rarity, mut illustrations)| {
                    if let Some(product_ids) = product_ids
                        .write()
                        .get_mut(&(card.card_number.clone(), rarity))
                    {
                        // nothing to match
                        if product_ids.is_empty() || illustrations.is_empty() {
                            return;
                        }

                        // only one possible match
                        if product_ids.len() == 1 && illustrations.len() == 1 {
                            let (product_id, _) = product_ids.swap_remove(0);
                            let illust = illustrations.swap_remove(0);
                            illust.lock().tcgplayer_product_ids = Some([product_id].into());
                            *product_ids_count.lock() += 1;
                            return;
                        }

                        // find the best match, otherwise
                        println!();
                        let images: Vec<_> = product_ids
                            // not in parallel: the lock is held, and a rayon thread that waits here
                            // can start another card, which deadlocks on the same lock
                            .iter()
                            .filter_map(|(product_id, img_path)| {
                                // download the image
                                println!("Checking TCGplayer image: {img_path}");
                                let resp = http_client()
                                    .get(img_path)
                                    .send()
                                    .map_err(|e| {
                                        eprintln!("Failed to download image: {img_path} {e:?}")
                                    })
                                    .ok()?;
                                if resp.status() != 200 {
                                    if DEBUG {
                                        eprintln!(
                                            "Failed to download image (status: {}) : {img_path}",
                                            resp.status()
                                        );
                                    }
                                    return None;
                                }
                                let tcgplayer_img = resp
                                    .bytes()
                                    .ok()
                                    .and_then(|bytes| image::load_from_memory(&bytes).ok())
                                    .or_else(|| {
                                        eprintln!("Failed to read image: {img_path}");
                                        None
                                    })?;
                                Some((*product_id, tcgplayer_img))
                            })
                            .collect();

                        let mut dists: Vec<_> = images
                            .into_iter()
                            .cartesian_product(illustrations.iter())
                            .map(|((product_id, tcgplayer_img), illust)| {
                                let dist = dist_tcgplayer_image(&illust.lock(), tcgplayer_img);

                                (product_id, illust, dist)
                            })
                            .collect();

                        // sort by best dist, then update the url
                        dists.sort_by_key(|d| {
                            (
                                d.2,
                                d.1.lock()
                                    .manage_id
                                    .english
                                    .iter()
                                    .flatten()
                                    .copied()
                                    .next()
                                    .unwrap_or(u32::MAX),
                            )
                        });

                        // modify the cards here, to avoid borrowing issue
                        // to handle multiple cards with the same image
                        let mut matches = SharedImageMatches::new(grids);
                        for (product_id, illust, dist) in dists {
                            let mut illust = illust.lock();
                            if matches.accept(product_id, &illust, dist) {
                                illust
                                    .tcgplayer_product_ids
                                    .get_or_insert_default()
                                    .insert(product_id);
                                product_ids.retain(|(u, _)| *u != product_id);
                                *product_ids_count.lock() += 1;

                                if DEBUG {
                                    // println!(
                                    //     "Updated card {:?} -> manage_id: {}, tcgplayer url: {} ({})",
                                    //     illust.card_number,
                                    //     illust.manage_id.unwrap(),
                                    //     illust.tcgplayer_product_ids.as_ref().unwrap(),
                                    //     dist
                                    // );
                                }
                            }
                        }
                    }
                });
        }
    });

    // remove empty product ids
    let mut product_ids = Arc::try_unwrap(product_ids).unwrap().into_inner();
    product_ids.retain(|_, product_ids| !product_ids.is_empty());
    // println!("AFTER: {urls:#?}");

    let product_id_count = *product_ids_count.lock();
    println!("{product_id_count} TCGplayer product ids updated ({product_ids_skipped} skipped)");
    for ((number, rare), product_ids) in product_ids {
        for product_id in product_ids {
            let product_id = product_id.0;
            println!("NO MATCH: [{number}, {rare}] - {product_id}");
        }
    }
}

/// Whether a TCGplayer product (`number`, `rarity`) is another printing than the illustration
/// (`card_number`, `card_rarity`): same card, but a known different rarity. Anything unexpected (another number, an
/// unknown rarity) keeps the stored product, a change on TCGplayer's side can't wipe them.
fn is_other_printing(
    card_number: &str,
    card_rarity: &CardRarity,
    number: &str,
    rarity: &str,
) -> bool {
    let rarity = CardRarity::from(rarity.to_string());
    number == card_number && !matches!(rarity, CardRarity::Other(_)) && rarity != *card_rarity
}

/// The "results" of a tcgcsv.com response.
fn fetch_results(url: &str) -> Result<Vec<Value>, String> {
    let value = http_client()
        .get(url)
        .send()
        .and_then(|resp| resp.error_for_status())
        .and_then(|resp| resp.json::<Value>())
        .map_err(|error| error.to_string())?;
    value["results"]
        .as_array()
        .cloned()
        .ok_or_else(|| "no results".to_string())
}

fn dist_tcgplayer_image(card: &CardIllustration, tcgplayer_img: DynamicImage) -> u64 {
    // compare the image to the card
    println!(
        "Checking Card image: {}",
        card.img_path.english.as_deref().unwrap_or_default()
    );

    let h1 = to_image_hash(&tcgplayer_img.into_rgb8(), Some(Language::English));
    let h2 = &card.img_hash;

    let dist = dist_hash(&h1, h2);

    if DEBUG {
        println!("TCGplayer hash: {h1}");
        println!("Card hash: {h2}");
        println!("Distance: {dist}");
    }

    dist
}

#[cfg(test)]
mod tests {
    use hocg_fan_sim_assets_model::Localized;

    use super::*;

    #[test]
    fn fixed_yuyutei_listing_goes_to_its_image() {
        let illust = |path: &str| CardIllustration {
            img_path: Localized::jp(path.to_owned()),
            ..Default::default()
        };
        let url = "/hocg/card/promo-hbp10/10019";
        assert!(yuyutei_listing_of(url, &illust("hPR/hBP02-028_P_2.webp")));
        assert!(!yuyutei_listing_of(url, &illust("hPR/hBP02-028_P.webp")));
        assert!(yuyutei_listing_of(
            "/hocg/card/heb01/10099",
            &illust("hEB01/hBP01-081_UR_02.webp")
        ));
    }

    #[test]
    fn tcgplayer_promos_are_promos_whatever_their_rarity() {
        let product = |id: u32, name: &str, group: &str, rarity: &str| {
            let mut product = TcgPlayerProduct {
                product_id: id,
                name: name.into(),
                image_url: String::new(),
                extended_data: vec![serde_json::json!({ "name": "Rarity", "value": rarity })],
                group_name: group.into(),
            };
            product.fix_product();
            product.extended_data[0]["value"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let promos = "hololive OFFICIAL CARD GAME Promos";
        assert_eq!(
            product(704934, "Lu-knights (P) (hBP03-105)", promos, "Uncommon"),
            "Promo"
        );
        assert_eq!(
            product(
                717544,
                "Mori Calliope (P) (hBP06-057) (Alternate Art)",
                promos,
                "Common"
            ),
            "Promo"
        );
        assert_eq!(
            product(
                682256,
                "Oozora Subaru (P) (hBP04-068) (Alternate Art)",
                "Curious Universe",
                "Uncommon"
            ),
            "Promo"
        );
        assert_eq!(
            product(
                699383,
                "Mori Calliope (C) (hBP06-057)",
                "Ayakashi Vermilion",
                "Common"
            ),
            "Common"
        );
    }

    #[test]
    fn tcgplayer_products_of_another_rarity_are_dropped() {
        let other =
            |number, rarity| is_other_printing("hBP03-105", &CardRarity::Uncommon, number, rarity);
        // 704934 Lu-knights (P) (hBP03-105)
        assert!(other("hBP03-105", "P"));
        assert!(!other("hBP03-105", "U"));
        // unexpected data on TCGplayer's side keeps the product
        assert!(!other("hBP03-105", "Unknown Rarity"));
        assert!(!other("hBP03-105", "Mythic"));
        assert!(!other("Unknown Number", "P"));
    }

    #[test]
    fn yuyutei_set_matches_the_image_folder() {
        let illust = CardIllustration {
            img_path: Localized::jp("hEB01/hBP01-081_UR_02.webp".to_owned()),
            ..Default::default()
        };
        assert!(same_yuyutei_set("/hocg/card/heb01/10099", &illust));
        assert!(!same_yuyutei_set("/hocg/card/hbp01/10100", &illust));
        assert!(!same_yuyutei_set("/hocg/card/promo-hbp10/10016", &illust));
        assert!(!same_yuyutei_set(
            "/hocg/card/heb01/10099",
            &CardIllustration::default()
        ));
    }
}
