//! The lists of AI models and voice packs Study Desk may download. Port of the readers in desktop/ai/catalog.js and
//! desktop/voice/catalog.js. The JSON files are the same ones the Electron version used.

use crate::settings::storage::{AiModel, Item};
use serde_json::Value;

pub const AI_CATALOG: &str = include_str!("../data/ai-catalog.json");
pub const VOICE_CATALOG: &str = include_str!("../data/voice-catalog.json");

fn s<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str).filter(|x| !x.is_empty())
}

/// Models that can really be downloaded (list-only entries are shown to the student but have no file).
pub fn ai_models(catalog: &Value) -> Vec<AiModel> {
    catalog["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m.get("listOnly").and_then(Value::as_bool) != Some(true))
        .filter_map(|m| {
            let id = s(m, "id")?;
            let file = s(m, "file")?;
            // a file name from the catalog must never reach outside the models folder
            (!file.contains(['/', '\\']) && file != "..").then(|| AiModel { id: id.into(), title: s(m, "title").or(s(m, "name")).unwrap_or(id).into(), file: file.into() })
        })
        .collect()
}

fn items(list: &Value) -> Vec<Item> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let id = s(p, "id")?;
            Some(Item { id: id.into(), title: s(p, "title").unwrap_or(id).into() })
        })
        .collect()
}

pub fn voice_packs(catalog: &Value) -> Vec<Item> {
    items(&catalog["packs"])
}

pub fn listen_packs(catalog: &Value) -> Vec<Item> {
    items(&catalog["ears"]["packs"])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_catalogs_parse_and_have_content() {
        let ai: Value = serde_json::from_str(AI_CATALOG).unwrap();
        let voice: Value = serde_json::from_str(VOICE_CATALOG).unwrap();
        let models = ai_models(&ai);
        assert!(models.len() >= 2);
        assert!(models.iter().any(|m| m.id == "nemotron-3-nano-4b" && m.file.ends_with(".gguf")));
        assert!(!voice_packs(&voice).is_empty());
        assert!(!listen_packs(&voice).is_empty());
    }

    #[test]
    fn list_only_and_unsafe_entries_are_skipped() {
        let c = serde_json::json!({"models": [
            {"id": "a", "name": "A", "file": "a.gguf"},
            {"id": "big", "name": "Big", "listOnly": true},
            {"id": "evil", "file": "../x"},
            {"id": "evil2", "file": "a/b"},
            {"id": "t", "title": "Titled", "file": "t.gguf"},
            {"file": "nameless.gguf"}
        ]});
        let m = ai_models(&c);
        assert_eq!(m.iter().map(|x| (x.id.as_str(), x.title.as_str())).collect::<Vec<_>>(), [("a", "A"), ("t", "Titled")]);
    }
}
