//! Web viewer reader mode: the main content of an HTML page as markdown.

/// A page reduced to its title and readable content.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Page {
    pub title: String,
    /// Reader mode: the article alone.
    pub markdown: String,
    /// Reader mode off: the whole page, navigation and footers included.
    pub full: String,
    /// Its source, and where that came from (nothing when it isn't HTML).
    pub html: std::sync::Arc<str>,
    pub base: String,
}

struct Tag<'a> {
    name: String,
    closing: bool,
    self_closing: bool,
    attrs: &'a str,
}

fn attr(attrs: &str, name: &str) -> Option<String> {
    let lower = attrs.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        if at > 0 && !lower.as_bytes()[at - 1].is_ascii_whitespace() {
            continue;
        }
        let rest = attrs[from..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let v = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or(""),
            _ => rest.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or(""),
        };
        return Some(decode(v));
    }
    None
}

/// HTML character references.
pub fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[1..].find(|c: char| c == ';' || c.is_whitespace() || c == '&').map(|e| e + 1);
        let named = end.filter(|e| rest.as_bytes().get(*e) == Some(&b';')).map(|e| &rest[1..e]);
        let ch = named.and_then(|n| match n {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "ndash" => Some('–'),
            "mdash" => Some('—'),
            "hellip" => Some('…'),
            "lsquo" => Some('‘'),
            "rsquo" => Some('’'),
            "ldquo" => Some('“'),
            "rdquo" => Some('”'),
            "copy" => Some('©'),
            _ if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32),
            _ if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        });
        match (ch, end) {
            (Some(c), Some(e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// `href` made absolute against the page URL.
pub fn resolve(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.contains("://") || href.starts_with("mailto:") || href.starts_with("data:") {
        return href.to_string();
    }
    let scheme_end = base.find("://").map_or(0, |i| i + 3);
    let scheme = &base[..scheme_end.saturating_sub(3)];
    if let Some(rest) = href.strip_prefix("//") {
        return format!("{scheme}://{rest}");
    }
    let host_end = base[scheme_end..].find('/').map_or(base.len(), |i| scheme_end + i);
    let origin = &base[..host_end];
    if href.starts_with('/') {
        return format!("{origin}{href}");
    }
    let path = base[host_end..].split(['?', '#']).next().unwrap_or("");
    if href.starts_with('#') || href.starts_with('?') {
        return format!("{origin}{path}{href}");
    }
    let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
    let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in href.split('/') {
        match seg {
            "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    format!("{origin}/{}", parts.join("/"))
}

fn tags(html: &str) -> impl Iterator<Item = Result<Tag<'_>, &str>> {
    let mut rest = html;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        if let Some(r) = rest.strip_prefix("<!--") {
            rest = r.find("-->").map_or("", |e| &r[e + 3..]);
            return Some(Err(""));
        }
        if rest.starts_with('<') && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') {
            let end = rest.find('>').unwrap_or(rest.len());
            let inner = &rest[1..end];
            rest = rest.get(end + 1..).unwrap_or("");
            let closing = inner.starts_with('/');
            let body = inner.trim_start_matches('/');
            let name_end = body.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(body.len());
            return Some(Ok(Tag {
                name: body[..name_end].to_ascii_lowercase(),
                closing,
                self_closing: inner.ends_with('/'),
                attrs: &body[name_end..],
            }));
        }
        let one = rest.chars().next().map_or(1, char::len_utf8);
        let end = rest[one..].find('<').map_or(rest.len(), |i| i + one);
        let text = &rest[..end];
        rest = &rest[end..];
        Some(Err(text))
    })
}

/// Of `SKIP`, what the whole page (reader mode off) shows.
const KEPT: [&str; 3] = ["nav", "footer", "aside"];
const SKIP: [&str; 14] = ["script", "style", "noscript", "svg", "nav", "footer", "aside", "form", "button", "iframe", "template", "select", "head", "dialog"];

/// The element's inner HTML (first occurrence), for picking the content.
fn inner<'a>(html: &'a str, name: &str) -> Option<&'a str> {
    let lower = html.to_ascii_lowercase();
    let open = format!("<{name}");
    let mut at = 0;
    let start = loop {
        let i = lower[at..].find(&open)? + at;
        let next = lower.as_bytes().get(i + open.len())?;
        if next.is_ascii_whitespace() || *next == b'>' {
            break lower[i..].find('>')? + i + 1;
        }
        at = i + open.len();
    };
    let end = lower.rfind(&format!("</{name}>")).filter(|e| *e >= start).unwrap_or(html.len());
    Some(&html[start..end])
}

struct Out {
    md: String,
    para: String,
    /// List marker (with indent) for the paragraph being built.
    lead: String,
    quote: usize,
    lists: Vec<Option<usize>>,
    /// The next block follows with a single newline (list items).
    tight: bool,
    link: Option<(String, usize)>,
    row: Vec<String>,
    rows: usize,
}

impl Out {
    /// End the paragraph. A link around it goes on in the next one.
    fn flush(&mut self) {
        self.end_link();
        self.write();
        self.start_link();
    }

    /// Write the open link's part of the paragraph.
    fn end_link(&mut self) {
        if let Some((href, at)) = &self.link
            && let Some(label) = self.para.get(at + 1..)
        {
            let label = label.trim().to_string();
            self.para.truncate(*at);
            if !label.is_empty() {
                self.para.push_str(&format!("[{label}]({})", href.replace(' ', "%20")));
            }
        }
    }

    /// Go on with the open link, from here.
    fn start_link(&mut self) {
        if let Some((_, at)) = &mut self.link {
            *at = self.para.len();
            self.para.push('[');
        }
    }

    fn write(&mut self) {
        let text = self.para.trim().to_string();
        self.para.clear();
        if text.is_empty() && self.lead.is_empty() {
            return;
        }
        let q = "> ".repeat(self.quote).trim_end().to_string() + if self.quote > 0 { " " } else { "" };
        if !self.md.is_empty() {
            self.md.push_str(if self.tight { "\n" } else { "\n\n" });
        }
        let lead = std::mem::take(&mut self.lead);
        let pad = " ".repeat(lead.len());
        for (i, line) in text.lines().enumerate() {
            if i > 0 {
                self.md.push('\n');
            }
            self.md.push_str(&q);
            self.md.push_str(if i == 0 { &lead } else { &pad });
            self.md.push_str(line.trim());
        }
        if text.is_empty() {
            self.md.push_str(&q);
            self.md.push_str(lead.trim_end());
        }
        self.tight = !self.lists.is_empty();
    }

    fn text(&mut self, t: &str) {
        let mut prev_space = self.para.is_empty() || self.para.ends_with([' ', '\n']);
        for c in t.chars() {
            if c.is_whitespace() {
                if !prev_space {
                    self.para.push(' ');
                }
                prev_space = true;
            } else {
                if matches!(c, '*' | '_' | '`' | '[' | ']' | '#') && self.link.is_none() {
                    self.para.push('\\');
                }
                self.para.push(c);
                prev_space = false;
            }
        }
    }
}

/// Reader mode: the page's `<article>` (or `<main>`, or `<body>`) as
/// markdown, with links and images made absolute.
pub fn to_markdown(html: &str, url: &str) -> Page {
    let title = inner(html, "title").map(|t| decode(t).split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
    let article = inner(html, "article").or_else(|| inner(html, "main")).or_else(|| inner(html, "body")).unwrap_or(html);
    let body = inner(html, "body").unwrap_or(html);
    Page { title, markdown: convert(article, url, true), full: convert(body, url, false), html: html.into(), base: url.to_string() }
}

/// Pasted HTML (a fragment copied from a page or a document) as markdown.
pub fn fragment_to_markdown(html: &str) -> String {
    let body = inner(html, "body").unwrap_or(html);
    // Browsers mark the copied part between these comments.
    let body = match (body.find("<!--StartFragment-->"), body.find("<!--EndFragment-->")) {
        (Some(a), Some(b)) if a < b => &body[a + 20..b],
        _ => body,
    };
    convert(body, "", false)
}

/// `content` as markdown; in reader mode navigation, sidebars and footers
/// are left out.
fn convert(content: &str, url: &str, reader: bool) -> String {
    let mut o = Out { md: String::new(), para: String::new(), lead: String::new(), quote: 0, lists: vec![], tight: false, link: None, row: vec![], rows: 0 };
    let mut skip: Option<(String, usize)> = None;
    let mut pre: Option<String> = None;
    for t in tags(content) {
        match t {
            Err(text) => {
                if skip.is_some() {
                    continue;
                }
                match &mut pre {
                    Some(p) => p.push_str(&decode(text)),
                    None => o.text(&decode(text)),
                }
            }
            Ok(tag) => {
                let n = tag.name.as_str();
                if let Some((s, depth)) = &mut skip {
                    if n == s {
                        if tag.closing {
                            *depth -= 1;
                            if *depth == 0 {
                                skip = None;
                            }
                        } else if !tag.self_closing {
                            *depth += 1;
                        }
                    }
                    continue;
                }
                if !tag.closing && SKIP.contains(&n) && !tag.self_closing && (reader || !KEPT.contains(&n)) {
                    skip = Some((n.to_string(), 1));
                    continue;
                }
                if let Some(p) = &mut pre {
                    if n == "pre" && tag.closing {
                        let code = std::mem::take(p);
                        pre = None;
                        o.flush();
                        if !o.md.is_empty() {
                            o.md.push_str("\n\n");
                        }
                        o.md.push_str("```\n");
                        o.md.push_str(code.trim_matches('\n'));
                        o.md.push_str("\n```");
                    } else if n == "br" {
                        p.push('\n');
                    }
                    continue;
                }
                match (n, tag.closing) {
                    ("pre", false) => {
                        o.flush();
                        pre = Some(String::new());
                    }
                    ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => {
                        o.flush();
                        let level = n[1..].parse::<usize>().unwrap_or(1);
                        o.para = format!("{} ", "#".repeat(level));
                        o.start_link();
                    }
                    ("p" | "div" | "section" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "figure" | "figcaption" | "dt" | "dd" | "header" | "table" | "details" | "summary", _) => o.flush(),
                    ("br", _) => o.para.push('\n'),
                    ("hr", _) => {
                        o.flush();
                        o.para.push_str("---");
                        o.flush();
                    }
                    ("blockquote", closing) => {
                        o.flush();
                        o.tight = false;
                        if closing {
                            o.quote = o.quote.saturating_sub(1);
                        } else {
                            o.quote += 1;
                        }
                    }
                    ("ul" | "ol", false) => {
                        if !o.lead.is_empty() || !o.para.trim().is_empty() {
                            o.flush();
                        }
                        o.lists.push((n == "ol").then_some(0));
                    }
                    ("ul" | "ol", true) => {
                        o.flush();
                        o.lists.pop();
                        o.tight = !o.lists.is_empty();
                    }
                    ("li", false) => {
                        o.flush();
                        let depth = o.lists.len().max(1) - 1;
                        let marker = match o.lists.last_mut() {
                            Some(Some(k)) => {
                                *k += 1;
                                format!("{k}. ")
                            }
                            _ => "- ".to_string(),
                        };
                        o.lead = format!("{}{marker}", "    ".repeat(depth));
                    }
                    ("li", true) => o.flush(),
                    ("strong" | "b", _) => o.para.push_str("**"),
                    ("em" | "i", _) => o.para.push('*'),
                    ("code" | "kbd", _) => o.para.push('`'),
                    ("del" | "s", _) => o.para.push_str("~~"),
                    ("mark", _) => o.para.push_str("=="),
                    ("a", false) => {
                        o.end_link();
                        o.link = attr(tag.attrs, "href").filter(|h| !h.starts_with("javascript:")).map(|h| (resolve(url, &h), 0));
                        o.start_link();
                    }
                    ("a", true) => {
                        o.end_link();
                        o.link = None;
                    }
                    ("img", false) => {
                        if let Some(src) = attr(tag.attrs, "src").filter(|s| !s.starts_with("data:")) {
                            let alt = attr(tag.attrs, "alt").unwrap_or_default();
                            o.para.push_str(&format!("![{}]({})", alt.replace(['[', ']'], ""), resolve(url, &src).replace(' ', "%20")));
                        }
                    }
                    ("td" | "th", false) => {
                        o.para.clear();
                        o.start_link();
                    }
                    ("td" | "th", true) => {
                        o.end_link();
                        let cell = std::mem::take(&mut o.para).trim().replace('|', "\\|").replace('\n', " ");
                        o.start_link();
                        o.row.push(cell);
                    }
                    ("tr", true) => {
                        let row = std::mem::take(&mut o.row);
                        if !row.is_empty() {
                            if !o.md.is_empty() {
                                o.md.push_str(if o.rows == 0 { "\n\n" } else { "\n" });
                            }
                            o.md.push_str(&format!("| {} |", row.join(" | ")));
                            if o.rows == 0 {
                                o.md.push_str(&format!("\n|{}", " --- |".repeat(row.len())));
                            }
                            o.rows += 1;
                        }
                    }
                    ("tbody" | "thead", _) => {}
                    _ => {}
                }
                if n == "table" && !tag.closing {
                    o.rows = 0;
                }
            }
        }
    }
    o.end_link();
    o.link = None;
    o.flush();
    o.md
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_urls() {
        let b = "https://ex.com/docs/guide/page.html?x=1";
        assert_eq!(resolve(b, "/a"), "https://ex.com/a");
        assert_eq!(resolve(b, "next.html"), "https://ex.com/docs/guide/next.html");
        assert_eq!(resolve(b, "../up"), "https://ex.com/docs/up");
        assert_eq!(resolve(b, "//cdn.ex.com/i.png"), "https://cdn.ex.com/i.png");
        assert_eq!(resolve(b, "#top"), "https://ex.com/docs/guide/page.html#top");
        assert_eq!(resolve("https://ex.com", "a"), "https://ex.com/a");
    }

    #[test]
    fn text_in_any_script() {
        assert_eq!(fragment_to_markdown("<p>العربية</p><p>é<b>日本</b> &lt;</p>"), "العربية\n\né**日本** <");
        // A comparison is not a tag.
        assert_eq!(fragment_to_markdown("<p>1 < 2 <é</p>"), "1 < 2 <é");
    }

    #[test]
    fn blocks_in_links() {
        assert_eq!(fragment_to_markdown("<a href='https://x.org/'><div>One</div><h3>Two</h3> three</a> four"), "[One](https://x.org/)\n\n### [Two](https://x.org/)\n\n[three](https://x.org/) four");
        assert_eq!(fragment_to_markdown("<a href='https://x.org/'><table><tr><td>a</td></tr></table></a>"), "| [a](https://x.org/) |\n| --- |");
        // Never closed.
        assert_eq!(fragment_to_markdown("<a href='https://x.org/'>a <a href='https://y.org/'>b"), "[a](https://x.org/)[b](https://y.org/)");
    }

    #[test]
    fn pasted_fragments() {
        assert_eq!(fragment_to_markdown("<meta charset='utf-8'><b>Bold</b> and <a href=\"https://x.org/a\">a link</a>"), "**Bold** and [a link](https://x.org/a)");
        assert_eq!(fragment_to_markdown("<html><body><!--StartFragment--><ul><li>one</li><li>two</li></ul><!--EndFragment--></body></html>"), "- one\n- two");
    }

    #[test]
    fn reader_mode_markdown() {
        let html = r#"<html><head><title> My &amp; Page </title><style>p{}</style></head><body>
<nav><a href="/">Home</a></nav>
<article><h1>Hello <em>world</em></h1>
<p>Some <b>bold</b> text with a <a href="/x">link</a> &mdash; ok.</p>
<script>var a = "<p>no</p>";</script>
<ul><li>one</li><li>two<ol><li>sub</li></ol></li></ul>
<blockquote><p>quoted</p></blockquote>
<pre><code>let x = 1;
&lt;y&gt;</code></pre>
<img src="pic.png" alt="A pic">
<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>
</article><footer>bye</footer></body></html>"#;
        let p = to_markdown(html, "https://ex.com/posts/1");
        assert_eq!(p.title, "My & Page");
        assert_eq!(
            p.markdown,
            "# Hello *world*\n\nSome **bold** text with a [link](https://ex.com/x) — ok.\n\n- one\n- two\n    1. sub\n\n> quoted\n\n```\nlet x = 1;\n<y>\n```\n\n![A pic](https://ex.com/posts/pic.png)\n\n| A | B |\n| --- | --- |\n| 1 | 2 |"
        );
        // The whole page keeps navigation and the footer, never scripts.
        assert!(p.full.starts_with("[Home](https://ex.com/)\n\n# Hello"));
        assert!(p.full.ends_with("bye") && !p.full.contains("no</p>"));
    }
}
