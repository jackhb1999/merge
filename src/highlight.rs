//! Lightweight, token-based syntax highlighting for diff content.
//!
//! This is intentionally small: a scanner over characters with per-language
//! keyword tables and comment prefixes. It covers the common languages in a
//! diff without embedding a grammar engine in the WASM component.

/// Escape text for HTML content and quoted attributes.
pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        escape_char(&mut out, ch);
    }
    out
}

fn escape_char(out: &mut String, ch: char) {
    match ch {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '"' => out.push_str("&quot;"),
        '\'' => out.push_str("&#39;"),
        _ => out.push(ch),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Language {
    Rust,
    JavaScript,
    TypeScript,
    Python,
    Java,
    Go,
    C,
    Cpp,
    CSharp,
    Html,
    Css,
    Json,
    Toml,
    Yaml,
    Shell,
    Sql,
    Markdown,
    Plain,
}

fn language_for(path: &str) -> Language {
    let name = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    let extension = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    match extension {
        "rs" => Language::Rust,
        "js" | "jsx" | "mjs" | "cjs" => Language::JavaScript,
        "ts" | "tsx" => Language::TypeScript,
        "py" | "pyw" => Language::Python,
        "java" => Language::Java,
        "go" => Language::Go,
        "c" | "h" => Language::C,
        "cpp" | "cc" | "cxx" | "hpp" | "hh" => Language::Cpp,
        "cs" => Language::CSharp,
        "html" | "htm" | "xml" | "vue" | "svg" => Language::Html,
        "css" | "scss" | "less" => Language::Css,
        "json" => Language::Json,
        "toml" => Language::Toml,
        "yaml" | "yml" => Language::Yaml,
        "sh" | "bash" | "zsh" => Language::Shell,
        "sql" => Language::Sql,
        "md" | "markdown" => Language::Markdown,
        _ => Language::Plain,
    }
}

fn keywords(language: Language) -> &'static [&'static str] {
    match language {
        Language::Rust => &[
            "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
            "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod",
            "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super",
            "trait", "true", "type", "unsafe", "use", "where", "while",
        ],
        Language::JavaScript | Language::TypeScript => &[
            "as",
            "async",
            "await",
            "break",
            "case",
            "catch",
            "class",
            "const",
            "continue",
            "default",
            "delete",
            "do",
            "else",
            "export",
            "extends",
            "false",
            "finally",
            "for",
            "from",
            "function",
            "if",
            "import",
            "in",
            "instanceof",
            "interface",
            "let",
            "new",
            "null",
            "of",
            "return",
            "static",
            "switch",
            "this",
            "throw",
            "true",
            "try",
            "type",
            "typeof",
            "undefined",
            "var",
            "void",
            "while",
            "yield",
        ],
        Language::Python => &[
            "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del",
            "elif", "else", "except", "False", "finally", "for", "from", "global", "if", "import",
            "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return",
            "True", "try", "while", "with", "yield",
        ],
        Language::Java | Language::CSharp => &[
            "abstract",
            "as",
            "bool",
            "break",
            "case",
            "catch",
            "class",
            "const",
            "continue",
            "default",
            "do",
            "else",
            "enum",
            "extends",
            "false",
            "final",
            "finally",
            "for",
            "if",
            "implements",
            "import",
            "in",
            "instanceof",
            "interface",
            "internal",
            "is",
            "namespace",
            "new",
            "null",
            "override",
            "package",
            "private",
            "protected",
            "public",
            "return",
            "static",
            "string",
            "struct",
            "switch",
            "this",
            "throw",
            "true",
            "try",
            "using",
            "var",
            "virtual",
            "void",
            "while",
        ],
        Language::Go => &[
            "break",
            "case",
            "chan",
            "const",
            "continue",
            "default",
            "defer",
            "else",
            "fallthrough",
            "for",
            "func",
            "go",
            "goto",
            "if",
            "import",
            "interface",
            "map",
            "package",
            "range",
            "return",
            "select",
            "struct",
            "switch",
            "type",
            "var",
        ],
        Language::C | Language::Cpp => &[
            "auto",
            "bool",
            "break",
            "case",
            "catch",
            "char",
            "class",
            "const",
            "constexpr",
            "continue",
            "default",
            "delete",
            "do",
            "double",
            "else",
            "enum",
            "extern",
            "false",
            "float",
            "for",
            "if",
            "inline",
            "int",
            "long",
            "namespace",
            "new",
            "nullptr",
            "private",
            "protected",
            "public",
            "return",
            "short",
            "signed",
            "sizeof",
            "static",
            "struct",
            "switch",
            "template",
            "this",
            "throw",
            "true",
            "try",
            "typedef",
            "union",
            "unsigned",
            "using",
            "virtual",
            "void",
            "while",
        ],
        Language::Sql => &[
            "ALTER", "AND", "AS", "ASC", "BY", "CREATE", "DELETE", "DESC", "DROP", "FROM", "GROUP",
            "HAVING", "INSERT", "INTO", "JOIN", "LIMIT", "NOT", "NULL", "ON", "OR", "ORDER",
            "SELECT", "SET", "TABLE", "UPDATE", "VALUES", "WHERE",
        ],
        Language::Shell => &[
            "case", "do", "done", "elif", "else", "esac", "fi", "for", "function", "if", "in",
            "local", "then", "while",
        ],
        Language::Html
        | Language::Css
        | Language::Json
        | Language::Toml
        | Language::Yaml
        | Language::Markdown
        | Language::Plain => &[],
    }
}

fn line_comment(language: Language) -> Option<&'static str> {
    match language {
        Language::Rust
        | Language::JavaScript
        | Language::TypeScript
        | Language::Java
        | Language::Go
        | Language::C
        | Language::Cpp
        | Language::CSharp
        | Language::Css => Some("//"),
        Language::Python
        | Language::Shell
        | Language::Toml
        | Language::Yaml
        | Language::Markdown
        | Language::Plain => Some("#"),
        Language::Sql => Some("--"),
        Language::Html => None,
        Language::Json => None,
    }
}

fn starts_with(chars: &[char], prefix: &str) -> bool {
    let mut iter = chars.iter();
    prefix.chars().all(|ch| iter.next() == Some(&ch))
}

fn push_plain(out: &mut String, chars: &[char]) {
    for ch in chars {
        escape_char(out, *ch);
    }
}

fn push_span(out: &mut String, class: &str, chars: &[char]) {
    if class.is_empty() {
        push_plain(out, chars);
        return;
    }
    out.push_str("<span class=\"tok-");
    out.push_str(class);
    out.push_str("\">");
    push_plain(out, chars);
    out.push_str("</span>");
}

const MAX_HIGHLIGHT_CHARS: usize = 4096;

/// Highlight one line of source. The path selects the keyword table.
pub fn highlight(content: &str, path: &str) -> String {
    let language = language_for(path);
    let comment = line_comment(language);
    let words = keywords(language);
    // A minified file can hold a single line of megabytes: colourising every
    // token there would make a click slow without showing anything useful.
    let mut chars: Vec<char> = content.chars().take(MAX_HIGHLIGHT_CHARS + 1).collect();
    if chars.len() > MAX_HIGHLIGHT_CHARS {
        chars.truncate(MAX_HIGHLIGHT_CHARS);
        chars.push('…');
    }
    let mut out = String::with_capacity(content.len() + 16);
    let mut index = 0;

    while index < chars.len() {
        if let Some(prefix) = comment
            && starts_with(&chars[index..], prefix)
        {
            push_span(&mut out, "c", &chars[index..]);
            break;
        }
        if starts_with(&chars[index..], "<!--") {
            push_span(&mut out, "c", &chars[index..]);
            break;
        }
        if matches!(chars[index], '"' | '\'' | '`') {
            let quote = chars[index];
            let start = index;
            index += 1;
            while index < chars.len() {
                if chars[index] == '\\' && index + 1 < chars.len() {
                    index += 2;
                    continue;
                }
                if chars[index] == quote {
                    index += 1;
                    break;
                }
                index += 1;
            }
            push_span(&mut out, "s", &chars[start..index]);
            continue;
        }
        if chars[index].is_ascii_digit() {
            let start = index;
            while index < chars.len()
                && (chars[index].is_ascii_alphanumeric() || matches!(chars[index], '_' | '.'))
            {
                index += 1;
            }
            push_span(&mut out, "n", &chars[start..index]);
            continue;
        }
        if chars[index].is_alphabetic() || chars[index] == '_' {
            let start = index;
            while index < chars.len() && (chars[index].is_alphanumeric() || chars[index] == '_') {
                index += 1;
            }
            let word: String = chars[start..index].iter().collect();
            let class = if words.contains(&word.as_str()) {
                "k"
            } else if chars.get(index) == Some(&'(') {
                "f"
            } else if word.chars().next().is_some_and(char::is_uppercase) {
                "t"
            } else {
                ""
            };
            push_span(&mut out, class, &chars[start..index]);
            continue;
        }
        push_plain(&mut out, &chars[index..index + 1]);
        index += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_html_before_wrapping_tokens() {
        let html = highlight("if x < 2 { return \"a&b\"; } // note", "main.rs");
        assert!(html.contains("tok-k\">if"));
        assert!(html.contains("&lt;"));
        assert!(html.contains("a&amp;b"));
        assert!(html.contains("tok-c\">// note"));
        assert!(!html.contains("<script"));
    }

    #[test]
    fn recognizes_languages_by_extension() {
        assert!(highlight("def foo():", "a.py").contains("tok-k\">def"));
        assert!(highlight("SELECT * FROM t", "a.sql").contains("tok-k\">SELECT"));
        assert_eq!(highlight("plain text", "a.unknown"), "plain text");
    }

    #[test]
    fn truncates_a_very_long_line() {
        let html = highlight(&"a".repeat(MAX_HIGHLIGHT_CHARS * 2), "a.rs");
        assert!(html.ends_with('…'));
        assert!(html.chars().count() <= MAX_HIGHLIGHT_CHARS + 1);
    }
}
