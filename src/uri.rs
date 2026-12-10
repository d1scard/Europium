//! Links that open a note from another app: `obsidian://`, which many notes
//! and tools already use.
//!
//! - `obsidian://ACTION?name=value&flag`
//! - `obsidian://vault/VAULT/PATH`, short for opening a note
//! - `obsidian:///PATH`, a file by where it is on the computer

use std::collections::BTreeMap;

pub const SCHEME: &str = "obsidian://";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UriRequest {
    pub action: String,
    pub params: BTreeMap<String, String>,
}

impl UriRequest {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.params.get(k).map(String::as_str)
    }

    fn open(params: impl IntoIterator<Item = (&'static str, String)>) -> Self {
        UriRequest { action: "open".into(), params: params.into_iter().map(|(k, v)| (k.to_string(), v)).collect() }
    }
}

/// `s` with its `%XX` escapes read; `None` when one is broken.
fn unescape(s: &str) -> Option<String> {
    let mut parts = s.split('%');
    let mut bytes = parts.next()?.as_bytes().to_vec();
    for part in parts {
        let digits = part.get(..2).filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))?;
        bytes.push(u8::from_str_radix(digits, 16).ok()?);
        bytes.extend_from_slice(&part.as_bytes()[2..]);
    }
    String::from_utf8(bytes).ok()
}

/// Read a link; `None` when it isn't one.
pub fn parse(uri: &str) -> Option<UriRequest> {
    let rest = uri.strip_prefix(SCHEME)?;
    if rest.starts_with('/') {
        let path = unescape(rest)?;
        // (`/C:/Notes` is `C:/Notes`.)
        let path = if cfg!(windows) { path.trim_start_matches('/').to_string() } else { path };
        return Some(UriRequest::open([("path", path)]));
    }
    if let Some(place) = rest.strip_prefix("vault/") {
        let (vault, file) = place.split_once('/').unwrap_or((place, ""));
        let file = Some(unescape(file)?).filter(|f| !f.is_empty()).map(|f| ("file", f));
        return Some(UriRequest::open([("vault", unescape(vault)?)].into_iter().chain(file)));
    }
    // What is after `#` is for web pages.
    let rest = rest.split('#').next()?;
    let (action, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut params = BTreeMap::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, "true"));
        params.insert(unescape(name)?, unescape(value)?);
    }
    Some(UriRequest { action: action.trim_end_matches('/').to_string(), params })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_forms() {
        let r = parse("obsidian://open?vault=My%20Vault&file=Folder%2FNote").unwrap();
        assert_eq!(r.action, "open");
        assert_eq!(r.get("vault"), Some("My Vault"));
        assert_eq!(r.get("file"), Some("Folder/Note"));

        let r = parse("obsidian://vault/My%20Vault/Folder/My%20Note").unwrap();
        assert_eq!(r.get("vault"), Some("My Vault"));
        assert_eq!(r.get("file"), Some("Folder/My Note"));

        let r = parse("obsidian:///home/u/Vault/a%20b%23.md").unwrap();
        assert_eq!(r.action, "open");
        #[cfg(not(windows))]
        assert_eq!(r.get("path"), Some("/home/u/Vault/a b#.md"));
    }

    #[test]
    fn query_rules() {
        let r = parse("obsidian://new?vault=V&name=N&silent&content=a%26b#frag").unwrap();
        assert_eq!(r.action, "new");
        assert_eq!(r.get("silent"), Some("true"));
        assert_eq!(r.get("content"), Some("a&b"));
        assert_eq!(r.get("content").map(str::len), Some(3));
        assert_eq!(parse("obsidian://search?query=tag%3A%23x").unwrap().get("query"), Some("tag:#x"));
        assert!(parse("https://x").is_none());
        assert!(parse("obsidian://open?file=%E0%A4%A").is_none());
        assert_eq!(parse("obsidian://choose-vault").unwrap().action, "choose-vault");
    }
}
