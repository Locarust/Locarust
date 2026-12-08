//! Linux check: Windows (and MySQL on Windows) ignore letter case, a Linux server does not.
//! `img/Logo.png` that is `img/logo.png` on disk works here and gives a 404 there; `FROM Users`
//! works here because MySQL on Windows stores tables in lower case, and fails on Linux.
//! Scans the project's own code (not vendor, node_modules or WordPress core) for both.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Folders whose files are not read (third-party or generated); their files are still known,
/// so a reference into vendor/ is checked.
const SKIP_SCAN: &[&str] = &["vendor", "node_modules", ".git", "storage", "cache", "tmp", "temp", "logs", "wp-admin", "wp-includes"];
/// Folders not even listed.
const SKIP_INDEX: &[&str] = &["node_modules", ".git"];
const CODE: &[&str] = &["php", "phtml", "inc", "html", "htm", "css", "scss", "less", "js", "mjs", "ts", "jsx", "tsx", "vue", "svelte", "twig", "tpl"];
const LINKED: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "svg", "webp", "avif", "ico", "bmp", "css", "js", "mjs", "php", "phtml", "inc", "html", "htm", "json", "xml",
    "txt", "woff", "woff2", "ttf", "otf", "eot", "mp4", "webm", "mp3", "ogg", "wav", "pdf", "zip", "twig", "tpl",
];
const MAX_FILES: usize = 4000;
const MAX_BYTES: u64 = 512 * 1024;
const MAX_FINDINGS: usize = 50;

#[derive(Debug, PartialEq)]
pub struct Finding {
    /// The file the reference is in, relative to the project ("inc/header.php").
    pub file: String,
    /// As written in the code.
    pub reference: String,
    /// The real name: a path relative to the project, or a table name.
    pub actual: String,
    pub table: bool,
}

struct Index {
    exact: HashSet<String>,
    lower: HashMap<String, String>,
    scan: Vec<PathBuf>,
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

fn index(root: &Path) -> Index {
    let mut idx = Index { exact: HashSet::new(), lower: HashMap::new(), scan: Vec::new() };
    let mut stack = vec![(root.to_path_buf(), false)];
    let mut seen = 0usize;
    while let Some((dir, skip)) = stack.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            seen += 1;
            if seen > 200_000 {
                return idx;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_symlink() {
                continue;
            }
            let r = rel(root, &path);
            if kind.is_dir() {
                if SKIP_INDEX.contains(&name.as_str()) {
                    continue;
                }
                let skip = skip || SKIP_SCAN.contains(&name.to_ascii_lowercase().as_str()) || r.eq_ignore_ascii_case("bootstrap/cache");
                stack.push((path, skip));
            } else {
                let ext = Path::new(&name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                if !skip && CODE.contains(&ext.as_str()) && !name.ends_with(".min.js") && idx.scan.len() < MAX_FILES
                    && entry.metadata().is_ok_and(|m| m.len() <= MAX_BYTES)
                {
                    idx.scan.push(path.clone());
                }
            }
            idx.lower.insert(r.to_lowercase(), r.clone());
            idx.exact.insert(r);
        }
    }
    idx
}

/// Quoted strings and CSS url(...) values in a file.
fn strings(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' || b == b'\'' || b == b'`' {
            let end = text[i + 1..].char_indices().take(300).find(|(_, c)| *c as u32 == b as u32 || *c == '\n').map(|(j, c)| (i + 1 + j, c));
            if let Some((j, c)) = end {
                if c != '\n' {
                    out.push(&text[i + 1..j]);
                    i = j + 1;
                    continue;
                }
            }
        } else if text[i..].starts_with("url(") {
            if let Some(j) = text[i + 4..].find(')').filter(|j| *j < 300) {
                let inner = text[i + 4..i + 4 + j].trim().trim_matches(['"', '\'']);
                out.push(inner);
            }
        }
        i += text[i..].chars().next().map_or(1, char::len_utf8);
    }
    out
}

/// A local file reference ("img/Logo.png", "/css/site.css?v=2"), cleaned; None for anything else.
fn as_path(s: &str) -> Option<&str> {
    let s = s.split(['?', '#']).next()?.trim();
    if s.len() < 3 || s.len() > 200 || s.contains("://") || s.starts_with("//") || s.starts_with("data:") || s.starts_with("mailto:") {
        return None;
    }
    if s.chars().any(|c| matches!(c, '<' | '>' | '{' | '}' | '$' | '\\' | '|' | '*' | '"' | '\'' | '\n' | '%' | '@' | '(' | ')' | ',' | ';' | '=')) {
        return None;
    }
    let ext = s.rsplit_once('.')?.1;
    (ext.len() <= 5 && !ext.contains('/') && LINKED.contains(&ext.to_ascii_lowercase().as_str())).then_some(s)
}

/// `base/reference` with . and .. resolved, relative to root; None when it leaves the project.
fn resolve(root: &Path, base: &Path, reference: &str) -> Option<String> {
    let mut parts: Vec<String> = base.strip_prefix(root).ok()?.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    for c in Path::new(reference.trim_start_matches('/')).components() {
        match c {
            Component::Normal(p) => parts.push(p.to_string_lossy().into_owned()),
            Component::ParentDir => {
                parts.pop()?;
            }
            _ => {}
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Table names after FROM / JOIN / INTO / UPDATE / TABLE in SQL text.
fn table_refs(text: &str) -> Vec<&str> {
    let lower = text.to_ascii_lowercase();
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    for kw in ["from", "join", "into", "update", "table"] {
        let mut start = 0;
        while let Some(at) = lower[start..].find(kw) {
            let at = start + at;
            start = at + kw.len();
            let before = at.checked_sub(1).map(|i| bytes[i]);
            if before.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$' || b == b'>' || b == b'.') {
                continue;
            }
            let rest = &text[start..];
            let trimmed = rest.trim_start_matches([' ', '\t', '\r', '\n']);
            if trimmed.len() == rest.len() {
                continue; // "fromage", "updated": the keyword must be followed by whitespace.
            }
            let ident_of = |s: &str| -> (usize, usize) {
                let tick = s.starts_with('`') as usize;
                let len = s[tick..].bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_').count();
                (tick, len)
            };
            let (tick, len) = ident_of(trimmed);
            if len == 0 {
                continue;
            }
            let mut name = &trimmed[tick..tick + len];
            // db.table: the table is the second part.
            let after = &trimmed[tick + len + tick..];
            if let Some(second) = after.strip_prefix('.') {
                let (t2, l2) = ident_of(second);
                if l2 > 0 {
                    name = &second[t2..t2 + l2];
                }
            }
            out.push(name);
        }
    }
    out
}

/// References whose letter case differs from the file on disk or the table in the database.
pub fn scan(root: &Path, docroot: &Path, tables: &[String]) -> Vec<Finding> {
    let idx = index(root);
    let mut found: Vec<Finding> = Vec::new();
    let mut reported: HashSet<(String, String)> = HashSet::new();
    let lower_tables: HashMap<String, &String> = tables.iter().map(|t| (t.to_ascii_lowercase(), t)).collect();
    for file in &idx.scan {
        if found.len() >= MAX_FINDINGS {
            break;
        }
        let Ok(bytes) = fs::read(file) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        let dir = file.parent().unwrap_or(root);
        let file_rel = rel(root, file);
        for s in strings(&text) {
            if let Some(reference) = as_path(s) {
                let candidates: Vec<String> = [dir, docroot, root].iter().filter_map(|base| resolve(root, base, reference)).collect();
                if candidates.iter().any(|c| idx.exact.contains(c)) {
                    continue;
                }
                if let Some(actual) = candidates.iter().find_map(|c| idx.lower.get(&c.to_lowercase())) {
                    if reported.insert((reference.to_string(), actual.clone())) {
                        found.push(Finding { file: file_rel.clone(), reference: reference.to_string(), actual: actual.clone(), table: false });
                    }
                }
            }
            if !lower_tables.is_empty() {
                for name in table_refs(s) {
                    if let Some(actual) = lower_tables.get(&name.to_ascii_lowercase()).filter(|t| t.as_str() != name) {
                        if reported.insert((name.to_string(), actual.to_string())) {
                            found.push(Finding { file: file_rel.clone(), reference: name.to_string(), actual: actual.to_string(), table: true });
                        }
                    }
                }
            }
        }
    }
    found.truncate(MAX_FINDINGS);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_letter_case_differences() {
        let root = std::env::temp_dir().join(format!("lr-case-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("img")).unwrap();
        fs::create_dir_all(root.join("inc")).unwrap();
        fs::create_dir_all(root.join("vendor/lib")).unwrap();
        fs::write(root.join("img/logo.png"), "").unwrap();
        fs::write(root.join("img/Banner.JPG"), "").unwrap();
        fs::write(root.join("inc/Header.php"), "<?php $r = $db->query(\"SELECT * FROM Users u JOIN `orders` o\"); ?>").unwrap();
        fs::write(root.join("vendor/lib/x.php"), "<img src=\"img/LOGO.png\">").unwrap();
        fs::write(
            root.join("index.php"),
            "<?php require __DIR__ . '/inc/header.php'; ?>\n<img src=\"img/Logo.png\"><img src='/img/Banner.JPG'>\n<a href=\"https://x.com/A.png\">\n<style>.a{background:url(img/LOGO.png?v=2)}</style>",
        )
        .unwrap();
        let tables = vec!["users".to_string(), "orders".to_string()];
        let found = scan(&root, &root, &tables);
        let pairs: Vec<(String, String, bool)> = found.iter().map(|f| (f.reference.clone(), f.actual.clone(), f.table)).collect();
        assert!(pairs.contains(&("/inc/header.php".into(), "inc/Header.php".into(), false)), "{pairs:?}");
        assert!(pairs.contains(&("img/Logo.png".into(), "img/logo.png".into(), false)), "{pairs:?}");
        assert!(pairs.contains(&("img/LOGO.png".into(), "img/logo.png".into(), false)), "{pairs:?}");
        assert!(pairs.contains(&("Users".into(), "users".into(), true)), "{pairs:?}");
        assert!(!pairs.iter().any(|p| p.0.contains("Banner") || p.0 == "orders" || p.0.contains("A.png")), "{pairs:?}");
        assert!(found.iter().all(|f| !f.file.starts_with("vendor")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn reads_table_names() {
        assert_eq!(table_refs("SELECT a FROM `Posts` p LEFT JOIN shop.Orders o"), vec!["Posts", "Orders"]);
        assert_eq!(table_refs("INSERT INTO Logs (a) VALUES (1)"), vec!["Logs"]);
        assert!(table_refs("updated_at fromage $this->from").is_empty());
    }
}
