// Copyright 2013 The Chromium Authors
// Copyright 2020 The Chromium Authors
// Rust adaptations of url/url_canon_path.cc (special URLs, byte input) and
// base/strings/escape.cc. Redistribution terms in LICENSE-Chromium.
const HEX: &[u8; 16] = b"0123456789ABCDEF";
fn escape(out: &mut String, b: u8) {
    out.push('%');
    out.push(HEX[(b >> 4) as usize] as char);
    out.push(HEX[(b & 15) as usize] as char)
}
pub fn query_value(s: &str, plus: bool) -> String {
    const MAP: [u32; 8] = [
        0xffffffff, 0xfc00987d, 0x78000001, 0xb8000001, 0xffffffff, 0xffffffff, 0xffffffff,
        0xffffffff,
    ];
    let mut result = String::with_capacity(s.len());
    for b in s.bytes() {
        if b == b' ' && plus {
            result.push('+')
        } else if MAP[(b >> 5) as usize] & (1 << (b & 31)) != 0 {
            escape(&mut result, b)
        } else {
            result.push(b as char)
        }
    }
    result
}
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}
fn dot(s: &[u8]) -> Option<&[u8]> {
    match s {
        [b'.', tail @ ..] | [b'%', b'2', b'E' | b'e', tail @ ..] => Some(tail),
        _ => None,
    }
}
pub fn special_path(path: &[u8]) -> String {
    let mut out = String::with_capacity(path.len() + 1);
    let separator = |b: &u8| matches!(*b, b'/' | b'\\');
    let mut parts = path.split(separator).peekable();
    if path.first().is_some_and(separator) {
        parts.next();
    }
    out.push('/');
    while let Some(part) = parts.next() {
        if let Some(rest) = dot(part) {
            if rest.is_empty() {
                continue;
            }
            if dot(rest) == Some(&[][..]) {
                if out.len() > 1 {
                    let cut = out[..out.len() - 1].rfind('/').unwrap_or(0);
                    out.truncate(cut + 1);
                }
                continue;
            }
        }
        for &b in part {
            match b {
                0..=32
                | 127..=255
                | b'"'
                | b'#'
                | b'<'
                | b'>'
                | b'?'
                | b'^'
                | b'`'
                | b'{'
                | b'|'
                | b'}' => escape(&mut out, b),
                _ => out.push(b as char),
            }
        }
        if parts.peek().is_some() {
            out.push('/')
        }
    }
    out
}
// Port of Chromium url_canon_query.cc, url_canon_internal.h (CHAR_QUERY)
// and DoCanonicalizeRef in url_canon_etc.cc, for Unicode URLs.
fn append_suffix(out: &mut String, bytes: &[u8], fragment: bool) {
    out.push(if fragment { '#' } else { '?' });
    for b in String::from_utf8_lossy(bytes).bytes() {
        let escape_it = matches!(b,0..=32|127..=255|b'"'|b'<'|b'>')
            || if fragment {
                b == b'`'
            } else {
                b == b'#' || b == 39
            };
        if escape_it {
            escape(out, b)
        } else {
            out.push(b as char)
        }
    }
}
// The url crate remains responsible for validation of the complete URL.
pub fn normalize(s: &str) -> String {
    let Some((scheme, tail)) = s.split_once("://") else {
        return s.into();
    };
    let Some(start) = tail.find(['/', '\\', '?', '#']) else {
        return s.into();
    };
    let (authority, rest) = tail.split_at(start);
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    let mut result = format!(
        "{scheme}://{authority}{}",
        special_path(&rest.as_bytes()[..end])
    );
    let suffix = &rest[end..];
    let (q, fragment) = suffix
        .split_once('#')
        .map_or((suffix, None), |(q, f)| (q, Some(f)));
    if let Some(query) = q.strip_prefix('?') {
        append_suffix(&mut result, query.as_bytes(), false)
    }
    if let Some(f) = fragment {
        append_suffix(&mut result, f.as_bytes(), true)
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn encoding() {
        assert_eq!(query_value("A+ &/?#~", true), "A%2B+%26%2F%3F%23~");
        assert_eq!(query_value("a b", false), "a%20b");
        assert_eq!(escape_html("<'a'>&\""), "&lt;&#39;a&#39;&gt;&amp;&quot;");
    }
    #[test]
    fn normalization() {
        assert_eq!(
            normalize("https://ex.test/a/%2E%2e/c|d?q=/#hello"),
            "https://ex.test/c%7Cd?q=/#hello"
        );
    }
    // Recorded with Chromium Headless 156.0.8078.79 via URL.pathname.
    #[test]
    fn compare_chromium() {
        #[derive(serde::Deserialize)]
        struct Case {
            input: String,
            expected: String,
        }
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../tests/chromium-paths.json")).unwrap();
        assert_eq!(cases.len(), 1000);
        for c in cases {
            assert_eq!(special_path(c.input.as_bytes()), c.expected, "{}", c.input);
        }
    }
    #[test]
    fn chromium_query_and_ref() {
        let fixtures: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../tests/chromium-query-fragment.json")).unwrap();
        assert_eq!(fixtures.len(), 1000);
        for case in fixtures {
            let input = case["input"].as_str().unwrap();
            let expected = case["expected"].as_str().unwrap();
            assert_eq!(normalize(input), expected, "{input}");
            assert_eq!(crate::model::web(input).as_deref(), Some(expected));
        }
    }
    #[test]
    fn empty_ref() {
        assert_eq!(normalize("https://a.com?#"), "https://a.com/?#")
    }
    include!("chromium_cases.rs");
    include!("suffix_cases.rs");
}
