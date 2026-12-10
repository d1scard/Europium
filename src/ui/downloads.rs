//! "Download attachments for current file": remote images embedded in a
//! note (`![](https://...)`) are fetched in the background, saved as
//! attachments and the embeds pointed at the copies.

use super::Workspace;
use std::sync::{Arc, Mutex};

/// One embed: its text in the note, and what was fetched for it.
type Fetched = Vec<(String, Result<(String, Vec<u8>), String>)>;

/// Downloads under way for a note.
pub struct Job {
    pub path: String,
    result: Arc<Mutex<Option<Fetched>>>,
}

/// The remote images a note embeds: (embed text, URL).
pub fn remote_embeds(text: &str) -> Vec<(String, String)> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r#"!\[[^\]\n]*\]\(\s*<?(https?://[^)\s>]+)>?(?:\s+"[^"]*")?\s*\)"#).unwrap());
    let mut out: Vec<(String, String)> = vec![];
    for c in re.captures_iter(text) {
        let embed = c[0].to_string();
        if !out.iter().any(|(e, _)| *e == embed) {
            out.push((embed, c[1].to_string()));
        }
    }
    out
}

/// The file type of downloaded bytes, from their first bytes.
fn sniff(bytes: &[u8]) -> Option<&'static str> {
    Some(match bytes {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xFF, 0xD8, 0xFF, ..] => "jpg",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        [b'%', b'P', b'D', b'F', ..] => "pdf",
        b if b.len() > 4 && String::from_utf8_lossy(&b[..b.len().min(512)]).contains("<svg") => "svg",
        _ => return None,
    })
}

/// A file name for a download: the URL's last part, with an extension.
fn file_name(url: &str, bytes: &[u8]) -> String {
    // The last part of the path (not the host).
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let path = path.split_once("://").map_or(path, |x| x.1).split_once('/').map_or("", |x| x.1);
    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let last = europium::links::percent_decode(last);
    let clean: String = last.chars().map(|c| if r#"\/:*?"<>|#^[]"#.contains(c) { '-' } else { c }).collect();
    let (stem, ext) = match clean.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && e.len() <= 5 => (s.to_string(), Some(e.to_string())),
        _ => (clean.clone(), None),
    };
    let stem = if stem.trim().is_empty() { "Downloaded image".to_string() } else { stem };
    let ext = sniff(bytes).map(str::to_string).or(ext).unwrap_or_else(|| "png".into());
    format!("{stem}.{ext}")
}

/// Start downloading the remote images of `path`.
pub fn start(ws: &mut Workspace, path: &str, ctx: &egui::Context) {
    let Some(text) = ws.buffer(path).map(|b| b.text.clone()) else { return };
    if europium::net::offline() {
        ws.notice(europium::net::STOPPED);
        return;
    }
    let embeds = remote_embeds(&text);
    if embeds.is_empty() {
        ws.notice("This note has no remote attachments.");
        return;
    }
    ws.notice(format!("Downloading {} {}...", embeds.len(), if embeds.len() == 1 { "attachment" } else { "attachments" }));
    let result: Arc<Mutex<Option<Fetched>>> = Arc::default();
    let (out, ctx) = (result.clone(), ctx.clone());
    std::thread::spawn(move || {
        let fetched: Fetched = embeds
            .into_iter()
            .map(|(embed, url)| {
                let r = europium::net::allowed().and_then(|()| ureq::get(&url)
                    .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) Europium")
                    .call()
                    .map_err(|e| e.to_string())
                    .and_then(|mut resp| resp.body_mut().with_config().limit(50 << 20).read_to_vec().map_err(|e| e.to_string())))
                    .map(|bytes| (file_name(&url, &bytes), bytes));
                (embed, r)
            })
            .collect();
        if let Ok(mut s) = out.lock() {
            *s = Some(fetched);
        }
        ctx.request_repaint();
    });
    ws.downloads.push(Job { path: path.to_string(), result });
}

/// Save what has arrived and point the note at it.
pub fn poll(ws: &mut Workspace) {
    let mut i = 0;
    while i < ws.downloads.len() {
        let done = ws.downloads[i].result.lock().ok().and_then(|mut s| s.take());
        let Some(fetched) = done else {
            i += 1;
            continue;
        };
        let job = ws.downloads.remove(i);
        let (mut ok, mut failed) = (0, 0);
        let mut swaps: Vec<(String, String)> = vec![];
        for (embed, r) in fetched {
            match r.and_then(|(name, bytes)| ws.save_attachment(&name, &bytes, Some(&job.path)).map_err(|e| e.to_string())) {
                Ok(saved) => {
                    swaps.push((embed, ws.attachment_link(&saved, &job.path)));
                    ok += 1;
                }
                Err(_) => failed += 1,
            }
        }
        if let Some(b) = ws.buffer(&job.path) {
            let mut t = b.text.clone();
            for (from, to) in &swaps {
                t = t.replace(from.as_str(), to);
            }
            b.set_text(t);
            ws.save(&job.path);
        }
        let mut msg = format!("Downloaded {ok} {}.", if ok == 1 { "attachment" } else { "attachments" });
        if failed > 0 {
            msg.push_str(&format!(" {failed} could not be downloaded."));
        }
        ws.notice(msg);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_remote_embeds_and_names_files() {
        let t = "![a](https://x.org/img/cat%20pic.png?s=1) ![[local.png]] [link](https://x.org/a.png) ![b](pics/c.png) ![a](https://x.org/img/cat%20pic.png?s=1)";
        assert_eq!(remote_embeds(t), vec![("![a](https://x.org/img/cat%20pic.png?s=1)".to_string(), "https://x.org/img/cat%20pic.png?s=1".to_string())]);
        assert_eq!(file_name("https://x.org/img/cat%20pic.png?s=1", b"\x89PNG...."), "cat pic.png");
        assert_eq!(file_name("https://x.org/render?id=3", b"\xFF\xD8\xFF\xE0"), "render.jpg");
        assert_eq!(file_name("https://x.org/", b""), "Downloaded image.png");
    }
}
