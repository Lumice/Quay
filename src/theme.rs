use serde_json::{json, Value};
use std::{collections::HashMap, env, fs, path::Path};
fn ini(path: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut section = "";
    let data = fs::read_to_string(path).unwrap_or_default();
    for line in data.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line.trim_matches(['[', ']']);
        } else if let Some((k, v)) = line.split_once('=') {
            map.insert(
                format!("{section}/{}", k.trim()),
                v.trim().trim_matches(['"', '\'']).into(),
            );
        }
    }
    map
}
pub fn palette() -> Value {
    let home = std::path::PathBuf::from(env::var_os("HOME").unwrap_or_default());
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(Into::into)
        .unwrap_or_else(|| home.join(".config"));
    let data = env::var_os("XDG_DATA_HOME")
        .map(Into::into)
        .unwrap_or_else(|| home.join(".local/share"));
    let globals = ini(&config.join("kdeglobals"));
    let rice = ini(&config.join("rice/current/theme.env"));
    let font = globals
        .get("General/font")
        .and_then(|f| f.split(',').next());
    let mut colors = &globals;
    let scheme;
    if let Some(name) = rice.get("/KDE_SCHEME").filter(|n| !n.contains(['/', '\\'])) {
        scheme = ini(&data.join("color-schemes").join(format!("{name}.colors")));
        if scheme.contains_key("Colors:Window/BackgroundNormal") {
            colors = &scheme
        }
    }
    let rgb = |k: &str| -> Option<String> {
        let b: Vec<u8> = colors
            .get(k)?
            .split(',')
            .take(3)
            .map(|p| p.trim().parse().ok())
            .collect::<Option<_>>()?;
        (b.len() == 3).then(|| format!("#{}", hex::encode(b)))
    };
    json!({"window":rgb("Colors:Window/BackgroundNormal"),"panel":rgb("Colors:View/BackgroundNormal"),"text":rgb("Colors:View/ForegroundNormal").or_else(||rgb("Colors:Window/ForegroundNormal")),"accent":rgb("Colors:View/DecorationFocus").or_else(||rgb("Colors:Selection/BackgroundNormal")),"font":font})
}
