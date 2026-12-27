//! Steam's depot configuration is independent of manifest IDs and file order.
//! Offline rules are the public OS, DLC parent and language from
//! https://api.steamcmd.net/v1/info/<appid> (2026-12-19). Never store keys.
use crate::archive::Archive;
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::{collections::HashMap, fs, path::Path, sync::LazyLock, time::Duration};

pub type Rules = HashMap<u32, (String, Option<u32>, Option<String>)>;
static BUNDLED: LazyLock<HashMap<u32, Rules>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("depot_rules.json")).expect("bundled depot data")
});
pub fn os(s: &str) -> Option<&'static str> {
    match s.trim().to_ascii_lowercase().as_str() {
        "windows" | "win32" | "win64" => Some("Windows"),
        "linux" => Some("Linux"),
        "macos" | "osx" | "mac" => Some("macOS"),
        _ => None,
    }
}
pub fn apply(a: &mut Archive, rules: &Rules) {
    for d in &mut a.depots {
        if let Some((platform, parent, language)) = rules.get(&d.id) {
            let Some(name) = os(platform) else { continue };
            d.platform = name;
            d.inferred = false;
            d.variant_group = parent.or(d.variant_group);
            if let Some(lang) = language.as_ref().filter(|l| !l.is_empty() && l.is_ascii()) {
                d.language = Some(lang.clone());
                if d.name.is_empty() || d.name == format!("Depot {}", d.id) {
                    d.name = format!("{}{}", lang[..1].to_uppercase(), &lang[1..]);
                }
            }
        }
    }
}
pub fn resolve(a: &mut Archive, cache: Option<&Path>) {
    if let Some(data) = BUNDLED.get(&a.app) {
        apply(a, data)
    }
    if let Some(folder) = cache {
        if let Ok(bytes) = fs::read(folder.join(format!("{}.json", a.app))) {
            if let Ok(rules) = serde_json::from_slice::<Rules>(&bytes) {
                apply(a, &rules)
            }
        }
    }
}
fn parse(data: &Value, id: u32) -> Result<Rules> {
    let depots = data["data"][id.to_string()]["depots"]
        .as_object()
        .context("No depot information available")?;
    let mut rules = Rules::new();
    for (key, value) in depots {
        let Ok(depot) = key.parse() else { continue };
        let cfg = &value["config"];
        let Some(platform) = cfg["oslist"].as_str().and_then(os) else {
            continue;
        };
        let parent = value["dlcappid"]
            .as_str()
            .and_then(|v| v.parse().ok())
            .or_else(|| {
                value["dlcappid"]
                    .as_u64()
                    .and_then(|v| u32::try_from(v).ok())
            });
        let lang = cfg["language"]
            .as_str()
            .filter(|s| s.len() <= 40 && s.is_ascii())
            .map(String::from);
        rules.insert(depot, (platform.into(), parent, lang));
    }
    ensure!(!rules.is_empty(), "No single-platform depots found");
    Ok(rules)
}
pub async fn lookup(id: u32, cache: &Path) -> Result<Rules> {
    ensure!(id != 0, "Missing app ID");
    let mut response = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()?
        .get(format!("https://api.steamcmd.net/v1/info/{id}"))
        .send()
        .await?
        .error_for_status()?;
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            data.len() + chunk.len() <= 4 << 20,
            "Depot response too large"
        );
        data.extend_from_slice(&chunk);
    }
    let rules = parse(&serde_json::from_slice(&data)?, id)?;
    fs::create_dir_all(cache)?;
    let mut file = tempfile::NamedTempFile::new_in(cache)?;
    serde_json::to_writer(&mut file, &rules)?;
    file.persist(cache.join(format!("{id}.json")))?;
    Ok(rules)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oslist_beats_names_and_depot_numbers() {
        let raw = serde_json::json!({"data":{"10":{"depots":{
            "11":{"name":"Linux DLC","config":{"oslist":"macos"},"dlcappid":"100"},
            "17":{"config":{"oslist":"linux","language":"english"},"dlcappid":100},
            "18":{"config":{"oslist":"windows,linux"}},
            "19":{},"branches":{}
        }}}});
        let rules = parse(&raw, 10).unwrap();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[&11], ("macOS".into(), Some(100), None));
        assert_eq!(
            rules[&17],
            ("Linux".into(), Some(100), Some("english".into()))
        );
        assert!(parse(&raw, 999).is_err());
    }
}
