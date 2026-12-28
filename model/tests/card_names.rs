use hocg_fan_sim_assets_model::{Card, Localized};
use serde::Deserialize;

/// JSON written before `former_names` / `meta_tags` existed.
const OLD_JSON: &str = r#"{
    "card_number": "hSD01-017",
    "name": { "jp": "マネちゃん", "en": "Manager-chan" },
    "card_type": { "support": "staff" },
    "max_amount": { "jp": 50, "en": 50 },
    "illustrations": []
}"#;

/// What the readers of the file knew before.
#[derive(Deserialize)]
struct OldCard {
    card_number: String,
    name: Localized<String>,
}

#[test]
fn names_and_meta_tags_are_additive() {
    let mut card: Card = serde_json::from_str(OLD_JSON).unwrap();
    assert_eq!(card.former_names, Localized::default());
    assert!(card.meta_tags.is_empty());

    // left out when empty
    let old = serde_json::from_str::<serde_json::Value>(OLD_JSON).unwrap();
    let mut json = serde_json::to_value(&card).unwrap();
    assert_eq!(json, old);

    card.former_names = Localized::en(vec!["Mane-chan".into()]);
    card.meta_tags = vec!["draw".into()];
    let text = serde_json::to_string(&card).unwrap();
    assert_eq!(serde_json::from_str::<Card>(&text).unwrap(), card);
    let old_card: OldCard = serde_json::from_str(&text).unwrap();
    assert_eq!(old_card.card_number, "hSD01-017");
    assert_eq!(old_card.name.english.as_deref(), Some("Manager-chan"));

    // the rest of the card is the same
    json = serde_json::from_str(&text).unwrap();
    let fields = json.as_object_mut().unwrap();
    assert_eq!(
        fields.remove("former_names"),
        Some(serde_json::json!({ "en": ["Mane-chan"] }))
    );
    assert_eq!(
        fields.remove("meta_tags"),
        Some(serde_json::json!(["draw"]))
    );
    assert_eq!(json, old);

    // the texts of the cards don't refer to the former names
    assert_eq!(card.names(), ["マネちゃん", "Manager-chan"]);
}
