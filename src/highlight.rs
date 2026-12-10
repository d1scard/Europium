//! Syntax highlighting for code blocks: a small lexer per language family
//! that classifies text the way Prism's token classes do, so the colours
//! can follow the original's `--code-*` variables.

use std::ops::Range;

/// Prism token kinds, grouped by the colour they share.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// comment, prolog, doctype
    Comment,
    /// keyword
    Keyword,
    /// string, char, attr-name, selector
    String,
    /// number, boolean
    Value,
    /// function, class-name, builtin, attr-value, atrule
    Function,
    /// operator
    Operator,
    /// property, variable, parameter
    Property,
    /// tag, constant, symbol
    Tag,
    /// punctuation
    Punctuation,
    /// regex, important
    Important,
}

#[derive(Default)]
struct Lang {
    line_comments: &'static [&'static str],
    block_comments: &'static [(&'static str, &'static str)],
    quotes: &'static [char],
    keywords: &'static [&'static str],
    literals: &'static [&'static str],
    builtins: &'static [&'static str],
    /// Capitalised identifiers are types (class-name).
    caps_types: bool,
    /// `$name` / `${...}` variables (shells, PHP, Perl).
    dollar_vars: bool,
    /// `@decorator` / `#[attr]` style annotations.
    annotations: bool,
    /// Keys before `:` / `=` at the start of a line (YAML, TOML, INI).
    keys: bool,
    /// Lisp-like: ignore operators.
    lisp: bool,
}

const C_OPS: &str = "+-*/%=!<>&|^~?:";

fn lang(name: &str) -> Option<Lang> {
    let n = name.trim().to_ascii_lowercase();
    let c_family = |keywords: &'static [&'static str], builtins: &'static [&'static str]| Lang {
        line_comments: &["//"],
        block_comments: &[("/*", "*/")],
        quotes: &['"', '\''],
        keywords,
        literals: &["true", "false", "null", "nullptr", "NULL", "None", "nil", "undefined", "NaN", "Infinity"],
        builtins,
        caps_types: true,
        annotations: true,
        ..Default::default()
    };
    Some(match n.as_str() {
        "rust" | "rs" => c_family(
            &["as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "type", "unsafe", "use", "where", "while", "yield"],
            &["Some", "Ok", "Err", "Vec", "String", "Option", "Result", "Box", "println", "print", "format", "vec", "panic", "assert", "assert_eq", "u8", "u16", "u32", "u64", "usize", "i8", "i16", "i32", "i64", "isize", "f32", "f64", "bool", "char", "str"],
        ),
        "js" | "javascript" | "jsx" | "mjs" | "cjs" | "ts" | "typescript" | "tsx" => {
            let mut l = c_family(
                &["async", "await", "break", "case", "catch", "class", "const", "continue", "debugger", "default", "delete", "do", "else", "export", "extends", "finally", "for", "from", "function", "get", "if", "import", "in", "instanceof", "interface", "let", "new", "of", "return", "set", "static", "super", "switch", "this", "throw", "try", "type", "typeof", "var", "void", "while", "with", "yield", "enum", "implements", "private", "protected", "public", "readonly", "as", "declare", "namespace", "abstract"],
                &["console", "window", "document", "Math", "JSON", "Promise", "Array", "Object", "String", "Number", "Boolean", "Map", "Set", "require", "module", "string", "number", "boolean", "any", "unknown", "never"],
            );
            l.quotes = &['"', '\'', '`'];
            l
        }
        "java" | "kotlin" | "kt" | "scala" | "groovy" | "dart" | "swift" | "cs" | "csharp" | "c#" => c_family(
            &["abstract", "as", "break", "case", "catch", "class", "const", "continue", "default", "do", "else", "enum", "extends", "extension", "final", "finally", "for", "fun", "func", "guard", "if", "implements", "import", "in", "interface", "internal", "is", "let", "namespace", "new", "object", "override", "package", "private", "protected", "public", "return", "sealed", "static", "struct", "super", "switch", "this", "throw", "throws", "try", "typealias", "using", "val", "var", "void", "when", "where", "while", "async", "await", "def", "trait", "with", "yield", "protocol", "self"],
            &["String", "Int", "Integer", "Long", "Double", "Float", "Boolean", "List", "Map", "Set", "println", "print", "System", "int", "long", "double", "float", "boolean", "char", "byte", "short"],
        ),
        "c" | "h" | "cpp" | "c++" | "cc" | "hpp" | "cxx" | "objc" | "objective-c" => {
            let mut l = c_family(
                &["auto", "break", "case", "catch", "class", "const", "constexpr", "continue", "default", "delete", "do", "else", "enum", "explicit", "extern", "for", "friend", "goto", "if", "inline", "namespace", "new", "noexcept", "operator", "private", "protected", "public", "register", "return", "sizeof", "static", "struct", "switch", "template", "this", "throw", "try", "typedef", "typename", "union", "using", "virtual", "volatile", "while"],
                &["int", "char", "float", "double", "void", "long", "short", "unsigned", "signed", "bool", "size_t", "std", "printf", "malloc", "free", "string", "vector", "cout", "endl"],
            );
            l.caps_types = false;
            l
        }
        "go" | "golang" => c_family(
            &["break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go", "goto", "if", "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type", "var"],
            &["string", "int", "int64", "float64", "bool", "byte", "rune", "error", "make", "len", "append", "cap", "new", "panic", "fmt", "iota"],
        ),
        "php" => {
            let mut l = c_family(
                &["abstract", "and", "as", "break", "case", "catch", "class", "clone", "const", "continue", "declare", "default", "do", "echo", "else", "elseif", "extends", "final", "finally", "fn", "for", "foreach", "function", "global", "if", "implements", "include", "interface", "namespace", "new", "or", "private", "protected", "public", "require", "return", "static", "switch", "throw", "trait", "try", "use", "var", "while"],
                &["array", "isset", "empty", "count", "strlen"],
            );
            l.line_comments = &["//", "#"];
            l.dollar_vars = true;
            l
        }
        "py" | "python" | "python3" => Lang {
            line_comments: &["#"],
            quotes: &['"', '\''],
            keywords: &["and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield", "match", "case"],
            literals: &["True", "False", "None"],
            builtins: &["print", "len", "range", "int", "str", "float", "list", "dict", "set", "tuple", "open", "enumerate", "zip", "map", "filter", "sorted", "isinstance", "super", "self"],
            caps_types: true,
            annotations: true,
            ..Default::default()
        },
        "rb" | "ruby" => Lang {
            line_comments: &["#"],
            quotes: &['"', '\''],
            keywords: &["alias", "and", "begin", "break", "case", "class", "def", "defined?", "do", "else", "elsif", "end", "ensure", "for", "if", "in", "module", "next", "not", "or", "redo", "rescue", "retry", "return", "self", "super", "then", "unless", "until", "when", "while", "yield", "require", "attr_accessor"],
            literals: &["true", "false", "nil"],
            builtins: &["puts", "print", "p"],
            caps_types: true,
            ..Default::default()
        },
        "lua" => Lang {
            line_comments: &["--"],
            quotes: &['"', '\''],
            keywords: &["and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if", "in", "local", "not", "or", "repeat", "return", "then", "until", "while"],
            literals: &["true", "false", "nil"],
            builtins: &["print", "pairs", "ipairs", "require", "table", "string", "math"],
            ..Default::default()
        },
        "sh" | "bash" | "shell" | "zsh" | "fish" | "console" | "shellsession" | "ps1" | "powershell" => Lang {
            line_comments: &["#"],
            quotes: &['"', '\''],
            keywords: &["if", "then", "else", "elif", "fi", "for", "in", "do", "done", "while", "until", "case", "esac", "function", "return", "local", "export", "set", "unset", "source", "alias", "end", "begin"],
            literals: &["true", "false"],
            builtins: &["echo", "cd", "ls", "cat", "grep", "sed", "awk", "git", "cargo", "npm", "sudo", "mkdir", "rm", "cp", "mv", "curl", "printf", "read", "test"],
            dollar_vars: true,
            ..Default::default()
        },
        "sql" | "mysql" | "postgresql" | "postgres" | "sqlite" => Lang {
            line_comments: &["--"],
            block_comments: &[("/*", "*/")],
            quotes: &['\'', '"', '`'],
            keywords: &[
                "select", "from", "where", "and", "or", "not", "insert", "into", "values", "update", "set", "delete", "create", "table", "drop", "alter", "add", "index", "primary", "key", "foreign", "references", "join", "inner", "left", "right", "outer", "on", "as", "group", "by", "order", "having", "limit", "offset", "distinct", "union", "all", "in", "is", "like", "between", "case", "when", "then", "else", "end", "asc", "desc", "view", "with", "exists", "default", "constraint", "unique",
            ],
            literals: &["null", "true", "false"],
            builtins: &["count", "sum", "avg", "min", "max", "coalesce", "int", "integer", "varchar", "text", "date", "timestamp", "boolean"],
            ..Default::default()
        },
        "json" | "json5" | "jsonc" => Lang { line_comments: &["//"], quotes: &['"'], literals: &["true", "false", "null"], ..Default::default() },
        "yaml" | "yml" => Lang { line_comments: &["#"], quotes: &['"', '\''], literals: &["true", "false", "null", "yes", "no", "~"], keys: true, ..Default::default() },
        "toml" | "ini" | "cfg" | "conf" | "properties" | "env" | "dotenv" => Lang { line_comments: &["#", ";"], quotes: &['"', '\''], literals: &["true", "false"], keys: true, ..Default::default() },
        "css" | "scss" | "sass" | "less" => Lang { block_comments: &[("/*", "*/")], line_comments: if n == "css" { &[] } else { &["//"] }, quotes: &['"', '\''], ..Default::default() },
        "html" | "xml" | "svg" | "htm" | "xhtml" | "vue" | "svelte" => Lang { block_comments: &[("<!--", "-->")], quotes: &['"', '\''], ..Default::default() },
        "lisp" | "clojure" | "clj" | "scheme" | "elisp" | "racket" => Lang {
            line_comments: &[";"],
            quotes: &['"'],
            keywords: &["def", "defn", "defun", "defmacro", "let", "if", "cond", "when", "lambda", "fn", "do", "loop", "define", "quote", "ns", "require"],
            literals: &["nil", "t", "true", "false"],
            lisp: true,
            ..Default::default()
        },
        "hs" | "haskell" | "elm" => Lang {
            line_comments: &["--"],
            block_comments: &[("{-", "-}")],
            quotes: &['"', '\''],
            keywords: &["case", "class", "data", "deriving", "do", "else", "if", "import", "in", "instance", "let", "module", "newtype", "of", "then", "type", "where"],
            literals: &["True", "False", "Nothing"],
            caps_types: true,
            ..Default::default()
        },
        "dockerfile" | "docker" => Lang {
            line_comments: &["#"],
            quotes: &['"', '\''],
            keywords: &["from", "run", "cmd", "label", "expose", "env", "add", "copy", "entrypoint", "volume", "user", "workdir", "arg", "onbuild", "as", "healthcheck", "shell"],
            dollar_vars: true,
            ..Default::default()
        },
        "diff" | "patch" => return Some(Lang { ..Default::default() }),
        _ => return None,
    })
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The highlighted spans of `code` written in `lang` (unknown languages
/// get none). Spans are byte ranges, in order, not overlapping.
pub fn highlight(lang_name: &str, code: &str) -> Vec<(Range<usize>, Kind)> {
    let n = lang_name.trim().to_ascii_lowercase();
    if matches!(n.as_str(), "html" | "xml" | "svg" | "htm" | "xhtml" | "vue" | "svelte") {
        return markup(code);
    }
    if matches!(n.as_str(), "css" | "scss" | "sass" | "less") {
        return css(code);
    }
    if is_markdown(&n) {
        return markdown(code);
    }
    if matches!(n.as_str(), "diff" | "patch") {
        return diff(code);
    }
    let Some(l) = lang(&n) else { return vec![] };
    let sql = matches!(n.as_str(), "sql" | "mysql" | "postgresql" | "postgres" | "sqlite");
    let json = n.starts_with("json");
    let shell = matches!(n.as_str(), "sh" | "bash" | "shell" | "zsh" | "fish" | "console" | "shellsession");
    let dockerfile = matches!(n.as_str(), "dockerfile" | "docker");
    let mut out = vec![];
    let b = code.as_bytes();
    let mut i = 0;
    let mut line_start = true;
    let mut prev_sig: Option<char> = None;
    while i < code.len() {
        let rest = &code[i..];
        let c = rest.chars().next().unwrap_or(' ');
        if c == '\n' {
            line_start = true;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        let at_line_start = line_start;
        line_start = false;
        // Comments.
        if let Some(lc) = l.line_comments.iter().find(|p| rest.starts_with(**p)) {
            // `#` in shells only starts a comment at a word boundary.
            let ok = !(shell && *lc == "#" && i > 0 && !b[i - 1].is_ascii_whitespace());
            if ok {
                let end = rest.find('\n').map_or(code.len(), |e| i + e);
                out.push((i..end, Kind::Comment));
                i = end;
                continue;
            }
        }
        if let Some((open, close)) = l.block_comments.iter().find(|(o, _)| rest.starts_with(*o)) {
            let end = rest[open.len()..].find(close).map_or(code.len(), |e| i + open.len() + e + close.len());
            out.push((i..end, Kind::Comment));
            i = end;
            continue;
        }
        // Strings (triple quotes for Python, escapes everywhere).
        if l.quotes.contains(&c) {
            let triple: String = std::iter::repeat_n(c, 3).collect();
            let (open_len, close) = if rest.starts_with(&triple) { (3, triple.as_str()) } else { (1, &rest[..1]) };
            let mut j = i + open_len;
            let end = loop {
                if j >= code.len() {
                    break code.len();
                }
                if b[j] == b'\\' {
                    j += 2;
                    continue;
                }
                if code[j..].starts_with(close) {
                    break j + close.len();
                }
                // Single-quoted strings end at the line (except backticks).
                if open_len == 1 && b[j] == b'\n' && c != '`' {
                    break j;
                }
                j += code[j..].chars().next().map_or(1, char::len_utf8);
            };
            let end = end.min(code.len());
            // JSON / YAML keys are properties.
            let after = code[end..].trim_start_matches([' ', '\t']);
            let kind = if (json || l.keys) && after.starts_with(':') { Kind::Property } else { Kind::String };
            out.push((i..end, kind));
            i = end;
            prev_sig = Some('"');
            continue;
        }
        // Numbers.
        if c.is_ascii_digit() || (c == '.' && rest[1..].starts_with(|d: char| d.is_ascii_digit()) && !prev_sig.is_some_and(is_ident)) {
            let end = rest.find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '.' || ch == '_')).map_or(code.len(), |e| i + e);
            out.push((i..end, Kind::Value));
            i = end;
            prev_sig = Some('0');
            continue;
        }
        // Variables.
        if l.dollar_vars && c == '$' {
            let r = &rest[1..];
            let len = if r.starts_with('{') {
                r.find('}').map_or(r.len(), |e| e + 1)
            } else {
                r.find(|ch: char| !(is_ident(ch) || (r.starts_with(|d: char| "@#?!$*-".contains(d)) && ch == r.chars().next().unwrap_or(' ')))).unwrap_or(r.len()).max(1)
            };
            out.push((i..i + 1 + len, Kind::Property));
            i += 1 + len;
            continue;
        }
        // Annotations / decorators / attributes.
        if l.annotations && (c == '@' || (c == '#' && rest.starts_with("#["))) {
            let end = if c == '#' { rest.find(']').map_or(code.len(), |e| i + e + 1) } else { rest[1..].find(|ch: char| !(is_ident(ch) || ch == '.')).map_or(code.len(), |e| i + 1 + e) };
            out.push((i..end, Kind::Function));
            i = end;
            continue;
        }
        // Identifiers and keywords.
        if is_ident_start(c) {
            let mut end = rest.find(|ch: char| !(is_ident(ch) || (l.lisp && "-?!*".contains(ch)))).map_or(code.len(), |e| i + e);
            // Rust macros: `name!`.
            let mut word = &code[i..end];
            if (n == "rust" || n == "rs") && code[end..].starts_with('!') && !code[end..].starts_with("!=") {
                out.push((i..end + 1, Kind::Function));
                i = end + 1;
                prev_sig = Some('a');
                continue;
            }
            if n == "ruby" && code[end..].starts_with('?') {
                end += 1;
                word = &code[i..end];
            }
            let next = code[end..].trim_start_matches([' ', '\t']);
            let lower = word.to_ascii_lowercase();
            let kw = |list: &[&str]| if sql || dockerfile { list.contains(&lower.as_str()) } else { list.contains(&word) };
            let kind = if l.keys && at_line_start && (next.starts_with(':') || next.starts_with('=')) {
                Some(Kind::Property)
            } else if kw(l.keywords) {
                Some(Kind::Keyword)
            } else if kw(l.literals) {
                Some(Kind::Value)
            } else if (next.starts_with('(') && !l.lisp) || kw(l.builtins) || (l.caps_types && word.starts_with(|ch: char| ch.is_uppercase()) && word.chars().any(|ch| ch.is_lowercase())) {
                Some(Kind::Function)
            } else if l.caps_types && word.len() > 1 && word.chars().all(|ch| ch.is_uppercase() || ch == '_' || ch.is_ascii_digit()) {
                Some(Kind::Tag)
            } else if prev_sig == Some('.') && !sql {
                Some(Kind::Property)
            } else if (l.lisp && prev_sig == Some('(')) || (shell && at_line_start) {
                Some(Kind::Function)
            } else {
                None
            };
            if let Some(k) = kind {
                out.push((i..end, k));
            }
            i = end;
            prev_sig = Some('a');
            continue;
        }
        // Operators and punctuation.
        let k = if C_OPS.contains(c) && !l.lisp {
            let end = rest.find(|ch: char| !C_OPS.contains(ch)).map_or(code.len(), |e| i + e);
            out.push((i..end, Kind::Operator));
            prev_sig = Some(c);
            i = end;
            continue;
        } else if "()[]{},;.".contains(c) {
            Kind::Punctuation
        } else {
            prev_sig = Some(c);
            i += c.len_utf8();
            continue;
        };
        out.push((i..i + c.len_utf8(), k));
        prev_sig = Some(c);
        i += c.len_utf8();
    }
    out
}

/// HTML / XML: tags, attribute names and values, comments, entities.
fn markup(code: &str) -> Vec<(Range<usize>, Kind)> {
    let mut out = vec![];
    let mut i = 0;
    while i < code.len() {
        let rest = &code[i..];
        if rest.starts_with("<!--") {
            let end = rest.find("-->").map_or(code.len(), |e| i + e + 3);
            out.push((i..end, Kind::Comment));
            i = end;
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            let end = rest.find('>').map_or(code.len(), |e| i + e + 1);
            out.push((i..end, Kind::Comment));
            i = end;
        } else if rest.starts_with('<') && rest[1..].starts_with(|c: char| c.is_alphabetic() || c == '/') {
            let end = rest.find('>').map_or(code.len(), |e| i + e + 1);
            let tag = &code[i..end];
            let name_end = tag[1..].find(|c: char| c.is_whitespace() || c == '>' || (c == '/' && !tag[1..].starts_with('/'))).map_or(tag.len(), |e| e + 1);
            out.push((i..i + name_end, Kind::Tag));
            // Attributes.
            let mut j = name_end;
            let tb = tag.as_bytes();
            while j < tag.len() {
                let c = tb[j] as char;
                if c.is_alphabetic() {
                    let e = tag[j..].find(|c: char| !(c.is_alphanumeric() || c == '-' || c == ':' || c == '_')).map_or(tag.len(), |e| j + e);
                    out.push((i + j..i + e, Kind::String));
                    j = e;
                } else if c == '"' || c == '\'' {
                    let e = tag[j + 1..].find(c).map_or(tag.len(), |e| j + e + 2);
                    out.push((i + j..i + e, Kind::Function));
                    j = e;
                } else if c == '=' || c == '/' || c == '>' {
                    out.push((i + j..i + j + 1, Kind::Punctuation));
                    j += 1;
                } else {
                    j += tag[j..].chars().next().map_or(1, char::len_utf8);
                }
            }
            i = end;
        } else if rest.starts_with('&') && rest.find(';').is_some_and(|e| e < 10 && !rest[1..e].contains(char::is_whitespace)) {
            let e = rest.find(';').unwrap_or(0);
            out.push((i..i + e + 1, Kind::Property));
            i += e + 1;
        } else {
            i += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    out
}

/// CSS: selectors, properties, values, at-rules, comments.
fn css(code: &str) -> Vec<(Range<usize>, Kind)> {
    let mut out = vec![];
    let mut i = 0;
    let mut depth = 0;
    let mut in_value = false;
    while i < code.len() {
        let rest = &code[i..];
        let c = rest.chars().next().unwrap_or(' ');
        if rest.starts_with("/*") {
            let end = rest.find("*/").map_or(code.len(), |e| i + e + 2);
            out.push((i..end, Kind::Comment));
            i = end;
            continue;
        }
        if c == '"' || c == '\'' {
            let end = rest[1..].find(c).map_or(code.len(), |e| i + e + 2);
            out.push((i..end, Kind::Property));
            i = end;
            continue;
        }
        if c == '@' {
            let end = rest[1..].find(|ch: char| !(ch.is_alphanumeric() || ch == '-')).map_or(code.len(), |e| i + e + 1);
            out.push((i..end, Kind::Function));
            i = end;
            continue;
        }
        match c {
            '{' => {
                depth += 1;
                in_value = false;
                out.push((i..i + 1, Kind::Punctuation));
                i += 1;
                continue;
            }
            '}' => {
                depth -= 1;
                in_value = false;
                out.push((i..i + 1, Kind::Punctuation));
                i += 1;
                continue;
            }
            ';' => {
                in_value = false;
                out.push((i..i + 1, Kind::Punctuation));
                i += 1;
                continue;
            }
            ':' if depth > 0 && !in_value => {
                in_value = true;
                out.push((i..i + 1, Kind::Punctuation));
                i += 1;
                continue;
            }
            _ => {}
        }
        if c.is_whitespace() {
            i += c.len_utf8();
            continue;
        }
        if depth == 0 {
            // Selector up to `{`.
            let end = rest.find(['{', '/']).map_or(code.len(), |e| i + e);
            let sel = code[i..end].trim_end();
            if !sel.is_empty() {
                out.push((i..i + sel.len(), Kind::String));
            }
            i = end.max(i + 1);
        } else if !in_value {
            let end = rest.find([':', ';', '}', '{']).map_or(code.len(), |e| i + e);
            let prop = code[i..end].trim_end();
            if !prop.is_empty() {
                out.push((i..i + prop.len(), Kind::Property));
            }
            i = end.max(i + 1);
        } else if c.is_ascii_digit() || c == '#' || (c == '.' && rest[1..].starts_with(|d: char| d.is_ascii_digit())) {
            let end = rest[1..].find(|ch: char| !(ch.is_alphanumeric() || ch == '.' || ch == '%')).map_or(code.len(), |e| i + e + 1);
            out.push((i..end, Kind::Value));
            i = end;
        } else if c.is_alphabetic() || c == '-' {
            let end = rest.find(|ch: char| !(ch.is_alphanumeric() || ch == '-' || ch == '_')).map_or(code.len(), |e| i + e);
            let kind = if code[end..].starts_with('(') { Kind::Function } else if &code[i..end] == "!important" { Kind::Important } else { Kind::Value };
            if code[i..end].starts_with(|ch: char| ch.is_alphabetic()) || code[end..].starts_with('(') {
                out.push((i..end, kind));
            }
            i = end.max(i + 1);
        } else if c == '!' && rest.starts_with("!important") {
            out.push((i..i + 10, Kind::Important));
            i += 10;
        } else {
            if "(),".contains(c) {
                out.push((i..i + 1, Kind::Punctuation));
            }
            i += c.len_utf8();
        }
    }
    out
}

/// Unified diffs: added and removed lines.
/// Whether a code block's language is Markdown.
pub fn is_markdown(lang: &str) -> bool {
    ["md", "markdown"].iter().any(|m| lang.trim().eq_ignore_ascii_case(m))
}

/// Markdown: headings, links, code, and the marks of the rest.
fn markdown(code: &str) -> Vec<(Range<usize>, Kind)> {
    let mut out = vec![];
    // An open fence: its mark and how long it is.
    let mut fence: Option<(char, usize)> = None;
    let mut blank = true;
    // Inside an indented block.
    let mut indented = false;
    let mut at = 0;
    for full in code.split_inclusive('\n') {
        let start = at;
        at += full.len();
        let line = full.trim_end_matches(['\n', '\r']);
        let body = line.trim_start();
        let pad = line.len() - body.len();
        let first = body.chars().next().unwrap_or(' ');
        let run = body.chars().take_while(|c| *c == first).count();
        if (first == '`' || first == '~') && run >= 3 {
            let closes = matches!(fence, Some((c, n)) if c == first && run >= n && body[run..].trim().is_empty());
            if fence.is_none() || closes {
                out.push((start + pad..start + pad + run, Kind::Punctuation));
                if fence.is_none() && body.len() > run {
                    out.push((start + pad + run..start + line.len(), Kind::Keyword));
                }
                fence = if closes { None } else { Some((first, run)) };
                blank = false;
                continue;
            }
        }
        if fence.is_some() {
            continue;
        }
        if body.is_empty() {
            blank = true;
            continue;
        }
        let deep = line.starts_with("    ") || line.starts_with('\t');
        if deep && (blank || indented) {
            indented = true;
            blank = false;
            out.push((start + pad..start + line.len(), Kind::Keyword));
            continue;
        }
        indented = false;
        blank = false;
        if first == '#' {
            out.push((start + pad..start + pad + run, Kind::Punctuation));
            if body.len() > run {
                out.push((start + pad + run..start + line.len(), Kind::Important));
            }
            continue;
        }
        // Rules, and the line under a table's head.
        if body.len() >= 3 && body.contains(['-', '*', '_']) && body.chars().all(|c| "-*_|: \t".contains(c)) {
            out.push((start + pad..start + line.len(), Kind::Punctuation));
            continue;
        }
        let mut i = 0;
        // Quote and list marks.
        while body[i..].starts_with('>') {
            out.push((start + pad + i..start + pad + i + 1, Kind::Punctuation));
            i += 1 + body[i + 1..].len() - body[i + 1..].trim_start().len();
        }
        let digits = body[i..].chars().take_while(char::is_ascii_digit).count();
        let mark = match body[i..].chars().next() {
            Some('*' | '+' | '-') => 1,
            Some(_) if digits > 0 && body[i + digits..].starts_with('.') => digits + 1,
            _ => 0,
        };
        if mark > 0 && body[i + mark..].starts_with([' ', '\t']) {
            out.push((start + pad + i..start + pad + i + mark, Kind::Punctuation));
            i += mark;
        }
        markdown_line(&body[i..], start + pad + i, &mut out);
    }
    out
}

/// The marks within a line of Markdown that starts at `at`.
fn markdown_line(s: &str, at: usize, out: &mut Vec<(Range<usize>, Kind)>) {
    let mut push = |r: Range<usize>, k: Kind| {
        if r.start < r.end {
            out.push((at + r.start..at + r.end, k));
        }
    };
    // Where emphasis ends, so that its end is a mark too.
    let mut ends: Vec<(usize, usize)> = vec![];
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        let c = rest.chars().next().unwrap_or(' ');
        if let Some(k) = ends.iter().position(|e| e.0 == i) {
            let (_, n) = ends.remove(k);
            push(i..i + n, Kind::Punctuation);
            i += n;
            continue;
        }
        match c {
            '\\' => {
                i += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
                continue;
            }
            '`' => {
                let n = rest.chars().take_while(|c| *c == '`').count();
                if let Some(e) = rest[n..].find(&rest[..n]) {
                    push(i..i + 2 * n + e, Kind::Keyword);
                    i += 2 * n + e;
                } else {
                    i += n;
                }
                continue;
            }
            '[' | '!' => {
                let bang = usize::from(c == '!');
                let t = &rest[bang..];
                // (`[[links]]` are not Markdown's own.)
                if t.starts_with('[')
                    && !t.starts_with("[[")
                    && let Some(close) = t.find(']').filter(|k| *k > 1)
                {
                    let after = &t[close + 1..];
                    if after.starts_with('(')
                        && let Some(e) = after.find(')')
                        && e > 1
                    {
                        push(i..i + bang, Kind::Operator);
                        let end = i + bang + close + 1 + e + 1;
                        push(i + bang..end, Kind::Property);
                        i = end;
                        continue;
                    }
                    // A reference, or a footnote.
                    if i == 0 && after.starts_with(": ") {
                        push(0..bang + 1, Kind::Punctuation);
                        push(bang + 1..bang + close, Kind::Property);
                        push(bang + close..bang + close + 2, Kind::Punctuation);
                        let from = bang + close + 2 + after[1..].len() - after[1..].trim_start().len();
                        let end = s[from..].find(char::is_whitespace).map_or(s.len(), |e| from + e);
                        push(from..end, Kind::Property);
                        i = end;
                        continue;
                    }
                }
            }
            '*' | '_' | '~' => {
                let n = rest.chars().take_while(|x| *x == c).count().min(2);
                let inside = &rest[n..];
                let word = c == '_' && s[..i].ends_with(char::is_alphanumeric);
                if (c != '~' || n == 2)
                    && !word
                    && !inside.starts_with(char::is_whitespace)
                    && let Some(e) = inside.find(&rest[..n]).filter(|e| *e > 0 && !inside[..*e].ends_with(char::is_whitespace))
                {
                    push(i..i + n, Kind::Punctuation);
                    ends.push((i + n + e, n));
                    i += n;
                    continue;
                }
            }
            '|' => push(i..i + 1, Kind::Punctuation),
            _ => {}
        }
        i += c.len_utf8();
    }
}

fn diff(code: &str) -> Vec<(Range<usize>, Kind)> {
    let mut out = vec![];
    let mut at = 0;
    for line in code.split_inclusive('\n') {
        let body = line.trim_end_matches('\n');
        let k = if body.starts_with("+++") || body.starts_with("---") || body.starts_with("@@") {
            Some(Kind::Function)
        } else if body.starts_with('+') {
            Some(Kind::String)
        } else if body.starts_with('-') {
            Some(Kind::Tag)
        } else {
            None
        };
        if let Some(k) = k {
            out.push((at..at + body.len(), k));
        }
        at += line.len();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(lang: &str, code: &str) -> Vec<(String, Kind)> {
        highlight(lang, code).into_iter().map(|(r, k)| (code[r].to_string(), k)).collect()
    }

    #[test]
    fn markdown_marks() {
        let code = "# Title\n- [a](http://b) `c` **d**\n\n    deep\n![x](y)\n[^1]: meaning more\n";
        let got: Vec<_> = highlight("md", code).into_iter().map(|(r, k)| (&code[r], k)).collect();
        use Kind::*;
        assert_eq!(got, [("#", Punctuation), (" Title", Important), ("-", Punctuation), ("[a](http://b)", Property), ("`c`", Keyword), ("**", Punctuation), ("**", Punctuation), ("deep", Keyword), ("!", Operator), ("[x](y)", Property), ("[", Punctuation), ("^1", Property), ("]:", Punctuation), ("meaning", Property)]);
        // Never out of order, whatever is typed.
        for t in ["***", "*a*b*", "**a*b**", "[[x]](y)", "`", "[](", "!", "\\", "> - * *x*", "_é_", "~~~\n# a", "[日](本) **語**"] {
            let mut at = 0;
            for (r, _) in highlight("md", t) {
                assert!(r.start >= at && t.get(r.clone()).is_some(), "{t}");
                at = r.end;
            }
        }
    }

    #[test]
    fn rust_tokens() {
        let k = kinds("rust", "fn main() {\n    // hi\n    let x: u32 = 42; println!(\"a{}\", x.len());\n}");
        assert!(k.contains(&("fn".into(), Kind::Keyword)));
        assert!(k.contains(&("main".into(), Kind::Function)));
        assert!(k.contains(&("// hi".into(), Kind::Comment)));
        assert!(k.contains(&("42".into(), Kind::Value)));
        assert!(k.contains(&("println!".into(), Kind::Function)));
        assert!(k.contains(&("\"a{}\"".into(), Kind::String)));
        assert!(k.contains(&("=".into(), Kind::Operator)));
        assert!(k.contains(&("u32".into(), Kind::Function)));
    }

    #[test]
    fn other_languages() {
        let k = kinds("python", "def f(a):\n    return \"\"\"doc\"\"\" if a else None  # c");
        assert!(k.contains(&("def".into(), Kind::Keyword)));
        assert!(k.contains(&("\"\"\"doc\"\"\"".into(), Kind::String)));
        assert!(k.contains(&("None".into(), Kind::Value)));
        assert!(k.contains(&("# c".into(), Kind::Comment)));
        let k = kinds("json", r#"{"a": "b", "n": 1, "t": true}"#);
        assert!(k.contains(&("\"a\"".into(), Kind::Property)));
        assert!(k.contains(&("\"b\"".into(), Kind::String)));
        assert!(k.contains(&("true".into(), Kind::Value)));
        let k = kinds("bash", "echo $HOME # x\ngit commit");
        assert!(k.contains(&("$HOME".into(), Kind::Property)));
        assert!(k.contains(&("git".into(), Kind::Function)));
        let k = kinds("sql", "SELECT name FROM users WHERE id = 1");
        assert!(k.contains(&("SELECT".into(), Kind::Keyword)));
        let k = kinds("html", "<a href=\"x\">hi</a><!-- c -->");
        assert!(k.contains(&("<a".into(), Kind::Tag)));
        assert!(k.contains(&("href".into(), Kind::String)));
        assert!(k.contains(&("\"x\"".into(), Kind::Function)));
        assert!(k.contains(&("<!-- c -->".into(), Kind::Comment)));
        let k = kinds("css", ".a > b { color: #fff; margin: 0 auto; }");
        assert!(k.contains(&(".a > b".into(), Kind::String)));
        assert!(k.contains(&("color".into(), Kind::Property)));
        assert!(k.contains(&("#fff".into(), Kind::Value)));
        let k = kinds("yaml", "name: Basalt\ncount: 3");
        assert!(k.contains(&("name".into(), Kind::Property)));
        assert!(kinds("unknown-lang", "x = 1").is_empty());
    }

    #[test]
    fn spans_are_ordered_and_disjoint() {
        for (lang, code) in [("rust", "let s = \"é\"; // ü\nx.y(1.5)"), ("js", "const a = `t ${b}`; /* c */"), ("css", "a{b:c}"), ("html", "<p class='x'>&amp;</p>")] {
            let v = highlight(lang, code);
            for w in v.windows(2) {
                assert!(w[0].0.end <= w[1].0.start, "{lang}: {:?}", v);
            }
            assert!(v.iter().all(|(r, _)| code.is_char_boundary(r.start) && code.is_char_boundary(r.end)));
        }
    }
}
