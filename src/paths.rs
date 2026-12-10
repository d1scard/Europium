//! Vault-relative path helpers.
//!
//! Vault paths always use `/` as the separator, have no leading or trailing
//! slash, and are in Unicode's NFC form, so that a name is the same however
//! it was typed. The root folder is the empty string.

use unicode_normalization::UnicodeNormalization;

/// The full path of a file or folder that exists, without links. Windows's
/// own answer begins with `\\?\`, which much of it doesn't take.
pub fn canonicalize(p: impl AsRef<std::path::Path>) -> std::io::Result<std::path::PathBuf> {
    let full = std::fs::canonicalize(p)?;
    if cfg!(windows)
        && let Some(rest) = full.to_str().and_then(|s| s.strip_prefix(r"\?\"))
        && rest.as_bytes().get(1) == Some(&b':')
        && rest.len() < 260
    {
        return Ok(rest.into());
    }
    Ok(full)
}

/// The address of a file on this computer. On Windows `C:\notes` is
/// `file:///C:/notes`, and `\\server\notes` is `file://server/notes`.
pub fn file_uri(p: &std::path::Path) -> String {
    let path = p.display().to_string();
    if cfg!(windows) { windows_uri(&path) } else { format!("file://{path}") }
}

fn windows_uri(path: &str) -> String {
    let path = path.replace('\\', "/");
    match path.strip_prefix("//") {
        Some(server) => format!("file://{server}"),
        None => format!("file:///{path}"),
    }
}

/// The name at the end of a path.
pub fn basename(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// The folder a path is in, `""` for the root.
pub fn dirname(p: &str) -> &str {
    p.rsplit_once('/').map_or("", |(dir, _)| dir)
}

/// Extension of the last segment without the dot, `""` when there is none.
pub fn extension(p: &str) -> &str {
    let name = basename(p);
    match name.rfind('.') {
        Some(i) if i > 0 => &name[i + 1..],
        _ => "",
    }
}

/// Last segment without its extension.
pub fn stem(p: &str) -> &str {
    let name = basename(p);
    match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    }
}

pub fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() { name.to_string() } else { format!("{dir}/{name}") }
}

/// Normalize a user- or OS-supplied relative path into vault form.
pub fn normalize(p: &str) -> String {
    let p: String = p.replace('\\', "/").replace(['\u{a0}', '\u{202f}'], " ").nfc().collect();
    p.split('/').filter(|s| !s.is_empty() && *s != ".").collect::<Vec<_>>().join("/")
}

/// Whether a file, or a folder it is in, has a name that starts with a dot.
/// Those aren't part of the vault.
pub fn is_hidden(p: &str) -> bool {
    p.split('/').any(|s| s.starts_with('.'))
}

/// True when `child` is `parent` or lies inside it.
pub fn is_within(child: &str, parent: &str) -> bool {
    parent.is_empty() || child == parent || (child.len() > parent.len() && child.starts_with(parent) && child.as_bytes()[parent.len()] == b'/')
}

#[cfg(windows)]
const INVALID_CHARS: &str = "*\"\\/<>:|?";
#[cfg(not(windows))]
const INVALID_CHARS: &str = "\\/:";

/// Characters a name may have, but which mean something else in a link.
pub const UNSAFE_LINK_CHARS: &str = "#^[]|";

/// Validate a new file or folder name the way the file explorer does.
/// Returns the user-facing error message on failure.
pub fn validate_name(name: &str) -> Result<(), String> {
    if name.chars().any(|c| INVALID_CHARS.contains(c)) {
        let list: Vec<String> = INVALID_CHARS.chars().map(String::from).collect();
        return Err(format!("A name can’t have any of these in it: {}", list.join(" ")));
    }
    if name.trim().is_empty() {
        return Err("Type a name.".into());
    }
    if name.starts_with('.') {
        return Err("A name can’t begin with a dot.".into());
    }
    #[cfg(windows)]
    {
        if name.ends_with('.') || name.ends_with(' ') {
            return Err("A name can’t end with a dot or a space.".into());
        }
        let s = stem(name).to_ascii_uppercase();
        let reserved = ["CON", "PRN", "AUX", "NUL"];
        let numbered = (s.starts_with("COM") || s.starts_with("LPT")) && s.len() == 4 && matches!(s.as_bytes()[3], b'1'..=b'9');
        if reserved.contains(&s.as_str()) || numbered {
            return Err("Your system keeps this name for itself.".into());
        }
    }
    Ok(())
}

/// Warning (not an error) shown when a name contains link-breaking chars.
pub fn link_safety_warning(name: &str) -> Option<String> {
    if name.chars().any(|c| UNSAFE_LINK_CHARS.contains(c)) {
        let list: Vec<String> = UNSAFE_LINK_CHARS.chars().map(String::from).collect();
        Some(format!("Links can’t reach a name with any of these in it: {}", list.join(" ")))
    } else {
        None
    }
}

pub const IMAGE_EXTS: &[&str] = &["bmp", "png", "jpg", "jpeg", "gif", "svg", "webp", "avif"];
pub const AUDIO_EXTS: &[&str] = &["mp3", "wav", "m4a", "3gp", "flac", "ogg", "oga", "opus"];
pub const VIDEO_EXTS: &[&str] = &["mp4", "webm", "ogv", "mov", "mkv"];

/// Kinds of file that can be opened.
pub fn is_supported_extension(ext: &str) -> bool {
    let e = ext.to_ascii_lowercase();
    let e = e.as_str();
    e == "md" || e == "canvas" || e == "base" || e == "pdf" || IMAGE_EXTS.contains(&e) || AUDIO_EXTS.contains(&e) || VIDEO_EXTS.contains(&e)
}

pub fn is_markdown(p: &str) -> bool {
    extension(p).eq_ignore_ascii_case("md")
}

pub fn is_image(p: &str) -> bool {
    IMAGE_EXTS.contains(&extension(p).to_ascii_lowercase().as_str())
}

pub fn is_audio(p: &str) -> bool {
    AUDIO_EXTS.contains(&extension(p).to_ascii_lowercase().as_str())
}

/// Display name: markdown files drop `.md`, other files keep their extension.
pub fn display_name(p: &str) -> &str {
    if is_markdown(p) { stem(p) } else { basename(p) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_on_windows() {
        assert_eq!(windows_uri(r"C:\My notes\a.png"), "file:///C:/My notes/a.png");
        assert_eq!(windows_uri(r"\\server\notes"), "file://server/notes");
    }

    #[test]
    fn segments() {
        assert_eq!(basename("a/b/c.md"), "c.md");
        assert_eq!(basename("c.md"), "c.md");
        assert_eq!(dirname("a/b/c.md"), "a/b");
        assert_eq!(dirname("c.md"), "");
        assert_eq!(extension("a/b.tar.gz"), "gz");
        assert_eq!(extension("a/.hidden"), "");
        assert_eq!(extension("a.b/c"), "");
        assert_eq!(stem("a/Note.md"), "Note");
        assert_eq!(display_name("x/Note.md"), "Note");
        assert_eq!(display_name("x/img.png"), "img.png");
    }

    #[test]
    fn normalizing() {
        assert_eq!(normalize("/a//b/./c/"), "a/b/c");
        assert_eq!(normalize("a\\b"), "a/b");
        // e + combining acute -> precomposed é
        assert_eq!(normalize("Cafe\u{301}.md"), "Caf\u{e9}.md");
    }

    #[test]
    fn hidden_and_within() {
        assert!(is_hidden(".obsidian/app.json"));
        assert!(is_hidden("a/.git"));
        assert!(!is_hidden("a/b.md"));
        assert!(is_within("a/b", "a"));
        assert!(is_within("a", "a"));
        assert!(!is_within("ab", "a"));
        assert!(is_within("anything", ""));
    }

    #[test]
    fn validation() {
        assert!(validate_name("Good name").is_ok());
        assert!(validate_name("a/b").is_err());
        assert!(validate_name("a:b").is_err());
        assert!(validate_name("").is_err());
        assert!(validate_name(".dot").is_err());
        assert!(link_safety_warning("a#b").is_some());
        assert!(link_safety_warning("ab").is_none());
    }
}
