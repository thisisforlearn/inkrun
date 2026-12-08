//! Small helpers shared by every module: escaping, URLs, slugs, time, dates.

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn url_decode(s: &str, plus_is_space: bool) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(hi), Some(lo)) = (hi, lo) {
                    out.push((hi * 16 + lo) as u8);
                    i += 3;
                    continue;
                }
                out.push(b'%');
                i += 1;
            }
            b'+' if plus_is_space => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A display name as the paper prints it: printable, single-spaced, short.
pub fn clean_name(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in s.chars() {
        if c.is_control()
            || matches!(
                c,
                '\u{200b}' | '\u{200c}' | '\u{200d}' | '\u{feff}' | '\u{2060}'
            )
        {
            continue;
        }
        if c.is_whitespace() {
            if !out.is_empty() && !space {
                out.push(' ');
                space = true;
            }
        } else {
            out.push(c);
            space = false;
        }
    }
    out.trim()
        .chars()
        .take(60)
        .collect::<String>()
        .trim()
        .to_string()
}

/// The editor's name, however it is dressed up: punctuation, case and ASCII
/// lookalikes do not make a second Vaibhav.
pub fn reserved_name(s: &str) -> bool {
    let skeleton: String = s
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    skeleton.contains("vaibhav")
}

pub fn slugify(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut dash = false;
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            dash = false;
        } else if (c.is_whitespace() || c == '-' || c == '_' || c == '.' || c == '/')
            && !out.is_empty()
            && !dash
        {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out.truncate(80);
    while out.ends_with('-') {
        out.pop();
    }
    out
}

pub fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out = String::new();
    for c in s.chars().take(max.saturating_sub(1)) {
        out.push(c);
    }
    if let Some(i) = out.rfind(' ') {
        if i > max / 2 {
            out.truncate(i);
        }
    }
    out.push('…');
    out
}

/// Drop inline Markdown marks so a line can be printed as plain text.
pub fn strip_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        match c {
            '*' | '_' | '`' => rest = &rest[1..],
            '!' if rest.starts_with("![") => {
                if let Some(close) = rest.find("](") {
                    if let Some(end) = rest[close + 2..].find(')') {
                        rest = &rest[close + 2 + end + 1..];
                        continue;
                    }
                }
                out.push('!');
                rest = &rest[1..];
            }
            '[' => {
                if let Some(close) = rest.find("](") {
                    if let Some(end) = rest[close + 2..].find(')') {
                        out.push_str(&rest[1..close]);
                        rest = &rest[close + 2 + end + 1..];
                        continue;
                    }
                }
                out.push('[');
                rest = &rest[1..];
            }
            _ => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

/// A plain-text excerpt of a Markdown body, for cards and feeds.
pub fn plain_excerpt(body: &str, max: usize) -> String {
    let mut text = String::new();
    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("```") || line == "---" {
            continue;
        }
        let mut l = line.trim_start_matches(['-', '*', '>', ' ']).to_string();
        if let Some(rest) = l.strip_prefix("1. ") {
            l = rest.to_string();
        }
        text.push_str(&l);
        text.push(' ');
    }
    truncate_chars(strip_inline(text.trim()).trim(), max)
}

pub fn bytes_human(n: u64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    let kb = n as f64 / 1024.0;
    if kb < 1024.0 {
        return format!("{kb:.1} KB");
    }
    let mb = kb / 1024.0;
    format!("{mb:.1} MB")
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// Civil date from Unix seconds, UTC. Returns (year, month 1-12, day, weekday 0=Sunday).
pub fn date_parts(ts: i64) -> (i64, u32, u32, usize) {
    let days = ts.div_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let wd = (days + 4).rem_euclid(7) as usize;
    (y, m, d, wd)
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + i64::from(m <= 2), m as u32, d as u32)
}

pub fn format_date(ts: i64) -> String {
    let (y, m, d, _) = date_parts(ts);
    format!("{d} {} {y}", MONTHS[(m - 1) as usize])
}

pub fn format_date_long(ts: i64) -> String {
    let (y, m, d, wd) = date_parts(ts);
    format!("{}, {d} {} {y}", WEEKDAYS[wd], MONTHS[(m - 1) as usize])
}

pub fn format_rfc2822(ts: i64) -> String {
    let (y, m, d, wd) = date_parts(ts);
    let secs = ts.rem_euclid(86_400);
    let h = secs / 3600;
    let min = (secs % 3600) / 60;
    let s = secs % 60;
    let wd3 = &WEEKDAYS[wd][..3];
    let mon3 = &MONTHS[(m - 1) as usize][..3];
    format!("{wd3}, {d:02} {mon3} {y} {h:02}:{min:02}:{s:02} +0000")
}

pub fn year_of(ts: i64) -> i64 {
    date_parts(ts).0
}

/// IMF-fixdate for the HTTP `Date` header: RFC 2822 with a GMT zone.
pub fn format_http_date(ts: i64) -> String {
    let s = format_rfc2822(ts);
    format!("{} GMT", s[..s.len().saturating_sub(5)].trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markup() {
        assert_eq!(
            html_escape("<script>alert('x&y')</script>"),
            "&lt;script&gt;alert(&#39;x&amp;y&#39;)&lt;/script&gt;"
        );
    }

    #[test]
    fn slugs_are_short_and_clean() {
        assert_eq!(slugify("Hello, World!"), "hello-world");
        assert_eq!(slugify("  --a  b--  "), "a-b");
        assert_eq!(slugify("東京"), "");
        assert_eq!(slugify("Rust & SQLite: a note"), "rust-sqlite-a-note");
    }

    #[test]
    fn urls_round_trip() {
        let enc = url_encode("a b&c=d/日");
        assert_eq!(url_decode(&enc, false), "a b&c=d/日");
        assert_eq!(url_decode("a+b", true), "a b");
        assert_eq!(url_decode("a%2Bb", true), "a+b");
        assert_eq!(url_decode("bad%zz", false), "bad%zz");
    }

    #[test]
    fn dates_are_civil() {
        assert_eq!(format_date(0), "1 January 1970");
        assert_eq!(format_date_long(0), "Thursday, 1 January 1970");
        // 2026-12-08 12:00 UTC
        assert_eq!(format_date(1_796_731_200), "8 December 2026");
        assert_eq!(
            format_rfc2822(1_796_731_200),
            "Tue, 08 Dec 2026 12:00:00 +0000"
        );
        // leap day
        assert_eq!(format_date(1_709_164_800), "29 February 2024");
        // before epoch
        assert_eq!(format_date(-1), "31 December 1969");
    }

    #[test]
    fn names_are_cleaned_and_reserved() {
        assert_eq!(clean_name("  A   b  "), "A b");
        assert_eq!(clean_name("Vaibhav\u{200b}"), "Vaibhav");
        assert_eq!(clean_name("Nul\u{0}Author"), "NulAuthor");
        assert!(reserved_name("Vaibhav."));
        assert!(reserved_name("vAiBhAv"));
        assert!(!reserved_name("Mira"));
    }

    #[test]
    fn excerpt_strips_markdown() {
        assert_eq!(
            plain_excerpt("# Head\n\nHello **world**.", 40),
            "Hello world."
        );
        assert_eq!(
            plain_excerpt("[a link](/x) and ![alt](/y.png)", 80),
            "a link and"
        );
        assert_eq!(truncate_chars("one two three", 8), "one two…");
    }
}
