// Copyright 2009 The Chromium Authors
// Copyright 2012 The Chromium Authors
// Adapted from net/http/http_byte_range.cc and net/http/http_util.cc.
// The original license is included in LICENSE-Chromium.
use base64::{
    alphabet,
    engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig},
    Engine as _,
};
use percent_encoding::percent_decode;
use std::ops::Range;

pub fn token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|c| (33..127).contains(&c) && !b"()<>@,;:\\\"/[]?={}".contains(&c))
}
pub fn valid_value(s: &str) -> bool {
    !s.bytes().any(|c| matches!(c, 0 | 10 | 13))
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ByteRange {
    Bounded(u64, u64),
    From(u64),
    Suffix(u64),
}
fn number(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse::<i64>().ok().map(|i| i as u64)
}
fn trim(s: &str) -> &str {
    s.trim_matches([' ', '\t'])
}
impl ByteRange {
    pub fn parse(header: &str) -> Option<Vec<Self>> {
        let (unit, parts) = header.split_once('=')?;
        if !trim(unit).eq_ignore_ascii_case("bytes") || !valid_value(header) {
            return None;
        }
        let mut list = vec![];
        for part in parts.split(',').map(trim).filter(|s| !s.is_empty()) {
            let (a, b) = part.split_once('-')?;
            let (a, b) = (trim(a), trim(b));
            let item = match (a, b) {
                ("", b) => Self::Suffix(number(b).filter(|x| *x > 0)?),
                (a, "") => Self::From(number(a)?),
                (a, b) => {
                    let start = number(a)?;
                    Self::Bounded(start, number(b).filter(|n| *n >= start)?)
                }
            };
            list.push(item);
        }
        (!list.is_empty()).then_some(list)
    }
    // Chromium stores inclusive bounds. Use exclusive ends for Rust slices.
    pub fn bounds(self, size: usize) -> Option<Range<usize>> {
        let n = size as u64;
        match self {
            Self::Bounded(a, b) if a < n && a <= b => Some(a as usize..(b.min(n - 1) + 1) as usize),
            Self::From(a) if a < n => Some(a as usize..size),
            Self::Suffix(b) if b > 0 => Some(n.saturating_sub(b) as usize..size),
            _ => None,
        }
    }
    pub fn header(self) -> String {
        match self {
            Self::Bounded(a, b) => format!("bytes={a}-{b}"),
            Self::From(a) => format!("bytes={a}-"),
            Self::Suffix(b) => format!("bytes=-{b}"),
        }
    }
}
// The resource loader can return only one contiguous slice per request.
pub fn single_range(value: &str) -> Option<ByteRange> {
    let list = ByteRange::parse(value)?;
    if list.len() != 1 {
        return None;
    }
    Some(list[0])
}
// Partial data URL processing from net/base/data_url.cc. Only the decoded
// payload and MIME essence are needed here. Parameters are not reserialized.
pub fn data_url(url: &str) -> Option<(String, Vec<u8>)> {
    let url = url.split('#').next()?.strip_prefix("data:")?;
    let (meta, encoded) = url.split_once(',')?;
    if !valid_value(meta) {
        return None;
    }
    let mut parts = meta.split(';').map(str::trim);
    let mime = parts.next()?.to_ascii_lowercase();
    let mime = if mime
        .split_once('/')
        .is_some_and(|(a, b)| token(a) && token(b))
    {
        mime
    } else {
        "text/plain".into()
    };
    let base64 = parts
        .next_back()
        .is_some_and(|p| p.eq_ignore_ascii_case("base64"));
    let mut bytes = percent_decode(encoded.as_bytes()).collect::<Vec<_>>();
    if base64 {
        bytes.retain(|b| !b.is_ascii_whitespace());
        let mode = if bytes.ends_with(b"=") {
            DecodePaddingMode::RequireCanonical
        } else {
            DecodePaddingMode::RequireNone
        };
        let codec = GeneralPurpose::new(
            &alphabet::STANDARD,
            GeneralPurposeConfig::new()
                .with_decode_padding_mode(mode)
                .with_decode_allow_trailing_bits(true),
        );
        bytes = codec.decode(&bytes).ok()?;
    }
    Some((mime, bytes))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chromium_ranges() {
        for (s, bounds) in [
            ("bytes=0-99", Some(0..100)),
            ("bytes=100-", Some(100..200)),
            ("bytes=-50", Some(150..200)),
            ("bytes=170-500", Some(170..200)),
            ("bytes=-300", Some(0..200)),
            ("bytes=201-", None),
        ] {
            let range = single_range(s).unwrap();
            assert_eq!(range.header(), s);
            assert_eq!(range.bounds(200), bounds)
        }
    }
    #[test]
    fn range_set() {
        assert_eq!(
            ByteRange::parse(" BYTES = 0 - 3,  10-, -15").unwrap(),
            vec![
                ByteRange::Bounded(0, 3),
                ByteRange::From(10),
                ByteRange::Suffix(15)
            ]
        );
        for s in [
            "bytes",
            "bytes=100",
            "items=10-30",
            "bytes=10-0",
            "bytes=-0",
            "bytes=-",
            "bytes=1-2,3-4",
            "bytes=9223372036854775808-",
            "bytes=1-\r\n",
        ] {
            assert!(single_range(s).is_none(), "{s}")
        }
    }
    #[test]
    fn fields() {
        assert!(valid_value("texto com espaços"));
        assert!(!valid_value("ok\r\nX: no"));
        assert!(token("X-Orbe_123"));
        for s in ["", "a b", "â", "(", "a\0", "/", "áé:"] {
            assert!(!token(s))
        }
    }
    #[test]
    fn inline_resources() {
        for (s, out) in [
            ("data:,hello%20world#x", "hello world"),
            ("data:image;BASE64,YQ%3D%3D", "a"),
            ("data:text/plain;charset=utf-8;base64,SG%20VsbG8", "Hello"),
            ("data:;base64;x,yQ==", "yQ=="),
            ("data:,A+B", "A+B"),
        ] {
            assert_eq!(data_url(s).unwrap().1, out.as_bytes())
        }
        assert_eq!(
            data_url("data:Image/PNG;base64,AA==").unwrap(),
            ("image/png".into(), vec![0])
        );
        assert!(data_url("data:;base64,?").is_none());
        assert!(data_url("data:nocomma").is_none());
    }
}
