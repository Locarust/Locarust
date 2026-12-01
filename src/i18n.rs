//! Translations. The English text itself is the key: `lang/<code>.json` maps it to the
//! translation and anything missing falls back to English, so a half-finished language
//! file still works. English and Turkish ship inside the exe; the `lang` folder on GitHub
//! is downloaded into etc/lang and wins, so new languages arrive without a new release.
//!
//! Placeholders look like `{name}`: `t!("{name} was created.", name = project)`.

use crate::core::write;
use crate::update::curl;
use serde_json::{Map, Value};
use std::fs;
use std::path::Path;
use std::sync::RwLock;

const EMBEDDED: &[(&str, &str)] = &[("en", include_str!("../lang/en.json")), ("tr", include_str!("../lang/tr.json"))];
const INDEX: &str = "https://api.github.com/repos/slaweally/Locarust/contents/lang";
const RAW: &str = "https://raw.githubusercontent.com/slaweally/Locarust/";

static CURRENT: RwLock<Option<Map<String, Value>>> = RwLock::new(None);

macro_rules! t {
    ($text:literal) => { $crate::i18n::t($text) };
    ($text:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        let mut s = $crate::i18n::t($text);
        $( s = s.replace(concat!("{", stringify!($name), "}"), &$value.to_string()); )+
        s
    }};
}

/// "en", "tr", "pt-br"...
pub fn valid_code(code: &str) -> bool {
    (2..=5).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
}

fn parse(text: &str) -> Option<Map<String, Value>> {
    serde_json::from_str::<Value>(text).ok()?.as_object().cloned()
}

/// The language's table: the embedded file overlaid with the downloaded one. Empty entries are dropped.
pub fn table(home: &Path, code: &str) -> Map<String, Value> {
    let mut map = EMBEDDED.iter().find(|(c, _)| *c == code).and_then(|(_, t)| parse(t)).unwrap_or_default();
    if let Some(remote) = fs::read_to_string(home.join(format!("etc/lang/{code}.json"))).ok().and_then(|t| parse(&t)) {
        map.extend(remote);
    }
    map.retain(|_, v| v.as_str().is_some_and(|s| !s.is_empty()));
    map
}

pub fn set(home: &Path, code: &str) {
    let map = table(home, if valid_code(code) { code } else { "en" });
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(map);
}

pub fn t(text: &str) -> String {
    CURRENT
        .read()
        .ok()
        .and_then(|m| m.as_ref()?.get(text)?.as_str().map(String::from))
        .unwrap_or_else(|| text.to_string())
}

/// Every language Locarust knows: (code, name in that language), sorted by name.
pub fn available(home: &Path) -> Vec<(String, String)> {
    let mut codes: Vec<String> = EMBEDDED.iter().map(|(c, _)| c.to_string()).collect();
    for entry in fs::read_dir(home.join("etc/lang")).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(code) = name.strip_suffix(".json").filter(|c| valid_code(c)) {
            if !codes.iter().any(|c| c == code) {
                codes.push(code.to_string());
            }
        }
    }
    let mut out: Vec<(String, String)> = codes
        .into_iter()
        .map(|code| {
            let name = table(home, &code)["_name"].as_str().unwrap_or(&code).to_string();
            (code, name)
        })
        .collect();
    out.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    out
}

/// Downloads the `lang` folder from GitHub into etc/lang. Broken files are skipped.
pub fn refresh(home: &Path) -> Result<usize, String> {
    let out = curl().arg(INDEX).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(t!("Could not fetch the language list: {error}", error = String::from_utf8_lossy(&out.stderr).trim()));
    }
    let list: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let mut saved = 0;
    for item in list.as_array().into_iter().flatten() {
        let (Some(name), Some(url)) = (item["name"].as_str(), item["download_url"].as_str()) else { continue };
        let Some(code) = name.strip_suffix(".json").filter(|c| valid_code(c)) else { continue };
        if !url.starts_with(RAW) {
            continue;
        }
        let Ok(file) = curl().arg(url).output() else { continue };
        let text = String::from_utf8_lossy(&file.stdout);
        if file.status.success() && parse(&text).is_some_and(|m| m.get("_name").is_some()) {
            write(&home.join(format!("etc/lang/{code}.json")), &text)?;
            saved += 1;
        }
    }
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// String literal starting right after the opening quote; returns (text, rest).
    fn literal(s: &str) -> Option<(String, &str)> {
        let mut out = String::new();
        let mut chars = s.char_indices();
        while let Some((i, c)) = chars.next() {
            match c {
                '"' => return Some((out, &s[i + 1..])),
                '\\' => match chars.next()?.1 {
                    'n' => out.push('\n'),
                    other => out.push(other),
                },
                c => out.push(c),
            }
        }
        None
    }

    /// Texts passed to `marker` ("t!(\"" in Rust, "t(\"" in JS), not preceded by an identifier character.
    fn calls(code: &str, marker: &str, keys: &mut BTreeSet<String>) {
        let mut rest = code;
        while let Some(i) = rest.find(marker) {
            let before = rest[..i].chars().next_back();
            rest = &rest[i + marker.len()..];
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.') {
                continue;
            }
            if let Some((text, after)) = literal(rest) {
                keys.insert(text);
                rest = after;
            }
        }
    }

    /// Visible HTML text and the title/placeholder/aria-label attributes (what app.js translates).
    fn html(page: &str, keys: &mut BTreeSet<String>) {
        let body = &page[page.find("</svg>").unwrap_or(0)..page.find("<script").unwrap_or(page.len())];
        for chunk in body.split('<').skip(1) {
            let (tag, text) = chunk.split_once('>').unwrap_or((chunk, ""));
            let text = text.trim();
            if text.chars().any(char::is_alphabetic) {
                keys.insert(text.to_string());
            }
            for attr in ["title=\"", "placeholder=\"", "aria-label=\""] {
                if let Some(v) = tag.find(attr).and_then(|i| tag[i + attr.len()..].split('"').next()) {
                    keys.insert(v.to_string());
                }
            }
        }
    }

    fn english_keys() -> BTreeSet<String> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut keys = BTreeSet::new();
        for entry in fs::read_dir(root.join("src")).unwrap().flatten() {
            // Comments and tests hold examples, not texts the user sees.
            let code = fs::read_to_string(entry.path()).unwrap();
            let code = code.split("#[cfg(test)]").next().unwrap_or_default();
            let code: String = code.lines().filter(|l| !l.trim_start().starts_with("//")).map(|l| format!("{l}\n")).collect();
            calls(&code, "t!(\"", &mut keys);
        }
        calls(&fs::read_to_string(root.join("ui/app.js")).unwrap(), "t(\"", &mut keys);
        html(&fs::read_to_string(root.join("ui/index.html")).unwrap(), &mut keys);
        keys
    }

    /// lang/en.json is the template translators copy: it must list every text in the code.
    /// Run `cargo test i18n` after changing texts; it rewrites en.json and fails once.
    #[test]
    fn english_file_lists_every_text() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let keys = english_keys();
        let mut map = Map::new();
        map.insert("_name".into(), "English".into());
        for k in &keys {
            map.insert(k.clone(), k.clone().into());
        }
        let fresh = serde_json::to_string_pretty(&Value::Object(map)).unwrap() + "\n";
        let path = root.join("lang/en.json");
        if fs::read_to_string(&path).unwrap_or_default().replace("\r\n", "\n") != fresh {
            fs::write(&path, fresh).unwrap();
            panic!("lang/en.json was out of date and has been rewritten; run the tests again.");
        }
        // Other languages may be incomplete (English fills in) but must not carry stale keys.
        for entry in fs::read_dir(root.join("lang")).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")) {
            let map = parse(&fs::read_to_string(entry.path()).unwrap()).expect("valid JSON object");
            let stale: Vec<_> = map.keys().filter(|k| *k != "_name" && !keys.contains(*k)).collect();
            assert!(stale.is_empty(), "{:?} has stale keys: {stale:#?}", entry.file_name());
            assert!(map["_name"].is_string(), "{:?} needs _name", entry.file_name());
        }
    }

    #[test]
    fn placeholders_and_fallback() {
        *CURRENT.write().unwrap() = Some(parse(r#"{"{n} files": "{n} dosya"}"#).unwrap());
        assert_eq!(t!("{n} files", n = 3), "3 dosya");
        assert_eq!(t!("Not translated"), "Not translated");
        assert!(valid_code("pt-br") && !valid_code("../x") && !valid_code("EN"));
    }
}
