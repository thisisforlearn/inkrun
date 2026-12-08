//! A small, safe Markdown renderer for posts.
//!
//! Supported: paragraphs, headings, fenced code, blockquotes, unordered and
//! ordered lists, horizontal rules, emphasis, strong, inline code, links and
//! images from the site's own media. Raw HTML is never passed through and every
//! literal character is escaped before any tag is emitted.

use crate::util::html_escape;

#[cfg(test)]
pub fn render(src: &str) -> String {
    render_levels(src, 0)
}

/// Render a post body inside an article page, where the page already owns the
/// one h1: body headings step down one level, and a leading h1 that repeats the
/// post's title is dropped rather than printed twice.
pub fn render_article(src: &str, title: &str) -> String {
    let mut lines: Vec<&str> = src.lines().collect();
    if let Some(pos) = lines.iter().position(|l| !l.trim().is_empty()) {
        let line = lines[pos].trim();
        if let Some(rest) = line.strip_prefix("# ") {
            if rest.trim().eq_ignore_ascii_case(title.trim()) {
                lines.remove(pos);
            }
        }
    }
    // The page owns h1. The shallowest head the author wrote becomes h2.
    let mut min_level = 7usize;
    for line in &lines {
        if let Some((level, _)) = heading(line.trim()) {
            min_level = min_level.min(level);
        }
    }
    let offset = if min_level == 7 {
        1
    } else {
        2 - min_level as isize
    };
    render_levels(&lines.join("\n"), offset)
}

fn render_levels(src: &str, offset: isize) -> String {
    let src = src.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = src.split('\n').collect();
    let mut out = String::with_capacity(src.len() + src.len() / 3);
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // fenced code
        if let Some(fence) = fence_marker(trimmed) {
            i += 1;
            let mut code = String::new();
            while i < lines.len() && !lines[i].trim_start().starts_with(fence) {
                code.push_str(lines[i]);
                code.push('\n');
                i += 1;
            }
            i += 1; // closing fence (or end)
            let lang = trimmed.trim_start_matches('`').trim();
            let lang = lang
                .chars()
                .take(24)
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect::<String>();
            out.push_str("<pre><code");
            if !lang.is_empty() {
                out.push_str(&format!(" class=\"language-{}\"", html_escape(&lang)));
            }
            out.push('>');
            out.push_str(&html_escape(code.trim_end_matches('\n')));
            out.push_str("</code></pre>\n");
            continue;
        }

        // heading
        if let Some((level, rest)) = heading(trimmed) {
            let level = (level as isize + offset).clamp(1, 6) as usize;
            out.push_str(&format!("<h{level}>{}</h{level}>\n", inline(rest, 0)));
            i += 1;
            continue;
        }

        // horizontal rule
        if is_rule(trimmed) {
            out.push_str("<hr>\n");
            i += 1;
            continue;
        }

        // blockquote
        if trimmed.starts_with('>') {
            let mut inner = String::new();
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                let l = lines[i].trim_start().trim_start_matches('>').trim_start();
                inner.push_str(l);
                inner.push(' ');
                i += 1;
            }
            out.push_str("<blockquote><p>");
            out.push_str(&inline(inner.trim(), 0));
            out.push_str("</p></blockquote>\n");
            continue;
        }

        // unordered list
        if is_ul(trimmed) {
            out.push_str("<ul>\n");
            while i < lines.len() && is_ul(lines[i].trim()) {
                let item = lines[i].trim()[2..].trim();
                out.push_str("<li>");
                out.push_str(&inline(item, 0));
                out.push_str("</li>\n");
                i += 1;
            }
            out.push_str("</ul>\n");
            continue;
        }

        // ordered list
        if is_ol(trimmed) {
            out.push_str("<ol>\n");
            while i < lines.len() && is_ol(lines[i].trim()) {
                let item = ordered_item(lines[i].trim());
                out.push_str("<li>");
                out.push_str(&inline(item, 0));
                out.push_str("</li>\n");
                i += 1;
            }
            out.push_str("</ol>\n");
            continue;
        }

        // paragraph
        let mut para = String::new();
        while i < lines.len() {
            let l = lines[i].trim();
            if l.is_empty()
                || fence_marker(l).is_some()
                || heading(l).is_some()
                || is_rule(l)
                || l.starts_with('>')
                || is_ul(l)
                || is_ol(l)
            {
                break;
            }
            if !para.is_empty() {
                para.push(' ');
            }
            para.push_str(l);
            i += 1;
        }
        out.push_str("<p>");
        out.push_str(&inline(&para, 0));
        out.push_str("</p>\n");
    }
    out
}

fn fence_marker(line: &str) -> Option<&'static str> {
    if line.starts_with("```") {
        Some("```")
    } else if line.starts_with("~~~") {
        Some("~~~")
    } else {
        None
    }
}

fn heading(line: &str) -> Option<(usize, &str)> {
    let hashes = line.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        Some((hashes, line[hashes..].trim()))
    } else {
        None
    }
}

fn is_rule(line: &str) -> bool {
    let line = line.trim();
    (line.len() >= 3)
        && (line.chars().all(|c| c == '-')
            || line.chars().all(|c| c == '*')
            || line.chars().all(|c| c == '_'))
}

fn is_ul(line: &str) -> bool {
    (line.starts_with("- ") || line.starts_with("* ") || line.starts_with("+ "))
        && !line[2..].trim().is_empty()
}

fn is_ol(line: &str) -> bool {
    let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
    digits > 0 && digits <= 3 && line[digits..].starts_with(". ")
}

fn ordered_item(line: &str) -> &str {
    let digits = line.chars().take_while(|c| c.is_ascii_digit()).count();
    line[digits + 2..].trim()
}

/// Render inline Markdown. `depth` bounds recursion so crafted input cannot
/// exhaust the stack.
fn inline(s: &str, depth: usize) -> String {
    if depth > 8 {
        return html_escape(s);
    }
    let mut out = String::with_capacity(s.len() + 16);
    let mut rest = s;

    while !rest.is_empty() {
        let c = rest.chars().next().unwrap();
        match c {
            '`' => {
                if let Some(end) = rest[1..].find('`') {
                    let code = &rest[1..1 + end];
                    out.push_str("<code>");
                    out.push_str(&html_escape(code));
                    out.push_str("</code>");
                    rest = &rest[end + 2..];
                } else {
                    push_escaped(&mut out, c);
                    rest = &rest[1..];
                }
            }
            '*' => {
                if rest.starts_with("**") {
                    if let Some(end) = rest[2..].find("**") {
                        out.push_str("<strong>");
                        out.push_str(&inline(&rest[2..2 + end], depth + 1));
                        out.push_str("</strong>");
                        rest = &rest[end + 4..];
                        continue;
                    }
                } else if let Some(end) = rest[1..].find('*') {
                    out.push_str("<em>");
                    out.push_str(&inline(&rest[1..1 + end], depth + 1));
                    out.push_str("</em>");
                    rest = &rest[end + 2..];
                    continue;
                }
                push_escaped(&mut out, c);
                rest = &rest[1..];
            }
            '!' if rest.starts_with("![") => {
                if let Some((label, url, consumed)) = parse_link(rest) {
                    let alt = html_escape(&crate::util::strip_inline(label));
                    if let Some(src) = safe_media_url(url) {
                        out.push_str(&format!(
                            "<img src=\"{}\" alt=\"{alt}\" loading=\"lazy\" decoding=\"async\">",
                            html_escape(src)
                        ));
                    } else {
                        out.push_str(&alt);
                    }
                    rest = &rest[consumed..];
                } else {
                    push_escaped(&mut out, c);
                    rest = &rest[1..];
                }
            }
            '[' => {
                if let Some((label, url, consumed)) = parse_link(rest) {
                    let text = inline(label, depth + 1);
                    if let Some(href) = safe_url(url) {
                        out.push_str(&format!("<a href=\"{}\">{text}</a>", html_escape(href)));
                    } else {
                        out.push_str(&text);
                    }
                    rest = &rest[consumed..];
                } else {
                    push_escaped(&mut out, c);
                    rest = &rest[1..];
                }
            }
            _ => {
                push_escaped(&mut out, c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

fn push_escaped(out: &mut String, c: char) {
    match c {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '"' => out.push_str("&quot;"),
        '\'' => out.push_str("&#39;"),
        _ => out.push(c),
    }
}

/// Parse `[label](url)` starting at the `[`. Returns label, url and bytes consumed.
fn parse_link(s: &str) -> Option<(&str, &str, usize)> {
    let start = if s.starts_with('!') { 2 } else { 1 };
    let close = s[start..].find(']')? + start;
    if !s[close + 1..].starts_with('(') {
        return None;
    }
    let url_start = close + 2;
    let url_end = s[url_start..].find(')')? + url_start;
    let url = s[url_start..url_end].trim();
    // Drop an optional title: [x](url "title")
    let url = match url.find(char::is_whitespace) {
        Some(i) => &url[..i],
        None => url,
    };
    Some((&s[start..close], url, url_end + 1))
}

fn safe_url(url: &str) -> Option<&str> {
    let url = url.trim();
    if url.is_empty()
        || url.starts_with("//")
        || url.contains('\\')
        || url.chars().any(|c| c.is_control())
    {
        return None;
    }
    let lower = url.to_ascii_lowercase();
    if url.starts_with('/') || url.starts_with('#') {
        return Some(url);
    }
    if lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")
    {
        return Some(url);
    }
    None
}

/// Images may only point at media this site serves: no third-party tracking.
fn safe_media_url(url: &str) -> Option<&str> {
    let url = url.trim();
    if url.starts_with("/media/") && !url.contains("..") && !url.contains("//") {
        Some(url)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_blocks() {
        assert_eq!(render("hello"), "<p>hello</p>\n");
        assert_eq!(render("# Title"), "<h1>Title</h1>\n");
        assert_eq!(render("- a\n- b"), "<ul>\n<li>a</li>\n<li>b</li>\n</ul>\n");
        assert_eq!(
            render("1. a\n2. b"),
            "<ol>\n<li>a</li>\n<li>b</li>\n</ol>\n"
        );
        assert_eq!(render("> quote"), "<blockquote><p>quote</p></blockquote>\n");
        assert_eq!(render("---"), "<hr>\n");
    }

    #[test]
    fn inline_marks() {
        assert_eq!(
            render("**bold** and *it*"),
            "<p><strong>bold</strong> and <em>it</em></p>\n"
        );
        assert_eq!(render("`a < b`"), "<p><code>a &lt; b</code></p>\n");
        assert_eq!(
            render("[site](https://example.com)"),
            "<p><a href=\"https://example.com\">site</a></p>\n"
        );
        assert_eq!(
            render("![a cat](/media/cat.png)"),
            "<p><img src=\"/media/cat.png\" alt=\"a cat\" loading=\"lazy\" decoding=\"async\"></p>\n"
        );
    }

    #[test]
    fn code_is_escaped() {
        assert_eq!(
            render("```rs\nfn main() { println!(\"<hi>\"); }\n```"),
            "<pre><code class=\"language-rs\">fn main() { println!(&quot;&lt;hi&gt;&quot;); }</code></pre>\n"
        );
    }

    #[test]
    fn never_emits_raw_html() {
        assert_eq!(
            render("<script>alert(1)</script>"),
            "<p>&lt;script&gt;alert(1)&lt;/script&gt;</p>\n"
        );
        assert_eq!(render("a < b"), "<p>a &lt; b</p>\n");
        assert_eq!(
            render("<img src=x onerror=alert(1)>"),
            "<p>&lt;img src=x onerror=alert(1)&gt;</p>\n"
        );
    }

    #[test]
    fn refuses_dangerous_urls() {
        let out = render("[x](javascript:alert(1))");
        assert!(!out.contains("href"), "{out}");
        assert!(out.contains("x"), "{out}");
        let out = render("[x](//evil.example)");
        assert!(!out.contains("href"), "{out}");
        let out = render("[x](data:text/html,<script>)");
        assert!(!out.contains("href"), "{out}");
        let out = render("![x](https://evil.example/p.png)");
        assert!(!out.contains("<img"), "{out}");
        let out = render("![x](/media/../secret)");
        assert!(!out.contains("<img"), "{out}");
    }

    #[test]
    fn attribute_breaking_is_escaped() {
        let out = render("[x](https://e.com/?a=\"b)");
        assert!(out.contains("&quot;"), "{out}");
        assert!(!out.contains("a=\"b"), "{out}");
    }

    #[test]
    fn article_demotes_and_drops_a_repeated_title() {
        let out = render_article("# Same title\n\n# A section\n\nText.", "Same Title");
        assert!(!out.contains("<h1>"), "{out}");
        assert!(out.contains("<h2>A section</h2>"), "{out}");
        let kept = render_article("# Another\n\nText.", "Same Title");
        assert!(kept.contains("<h2>Another</h2>"), "{kept}");
    }

    #[test]
    fn deep_nesting_terminates() {
        let s = "*".repeat(200) + "x" + &"*".repeat(200);
        let _ = render(&s);
    }
}
