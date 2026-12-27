// Decode once, before the HTML parser. Only scan the initial 1024 bytes.
use encoding_rs::{Encoding, UTF_16BE, UTF_16LE, UTF_8, WINDOWS_1252};
fn meta(bytes: &[u8]) -> Option<&'static Encoding> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_ascii_lowercase();
    let mut rest = head.as_str();
    while let Some((_, r)) = rest.split_once('<') {
        if let Some(comment) = r.strip_prefix("!--") {
            rest = comment.split_once("-->")?.1;
            continue;
        }
        rest = r;
        let Some(tag) = r.strip_prefix("meta") else {
            continue;
        };
        if !tag.starts_with(char::is_whitespace) {
            continue;
        }
        let Some((s, _)) = tag.split_once('>') else {
            break;
        };
        let Some((left, right)) = s.split_once("charset") else {
            continue;
        };
        if !left.ends_with(char::is_whitespace) && !left.ends_with(';') {
            continue;
        }
        let Some(label) = right.trim_start().strip_prefix('=') else {
            continue;
        };
        let label = label
            .trim_start()
            .trim_start_matches(['\'', '"'])
            .split(['\'', '"', ' ', '/', ';', '\t', '\n', '\r'])
            .next()?;
        if let Some(enc) = Encoding::for_label_no_replacement(label.as_bytes()) {
            return Some(if enc == UTF_16LE || enc == UTF_16BE {
                UTF_8
            } else {
                enc
            });
        }
    }
    None
}
pub fn decode(bytes: &[u8], header: &str, html: bool) -> String {
    if let Some((bom, n)) = Encoding::for_bom(bytes) {
        return bom.decode_without_bom_handling(&bytes[n..]).0.into_owned();
    }
    let declared = header.split(';').skip(1).find_map(|pair| {
        let (k, v) = pair.trim().split_once('=')?;
        if !k.trim().eq_ignore_ascii_case("charset") {
            return None;
        }
        Encoding::for_label_no_replacement(v.trim().trim_matches(['\'', '"']).as_bytes())
    });
    let enc = declared
        .or_else(|| if html { meta(bytes) } else { None })
        .unwrap_or_else(|| {
            if html && std::str::from_utf8(bytes).is_err() {
                WINDOWS_1252
            } else {
                UTF_8
            }
        });
    enc.decode_without_bom_handling(bytes).0.into_owned()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy() {
        assert_eq!(
            decode(b"caf\xe9", "text/html; Charset=\"iso-8859-1\"", true),
            "café"
        );
        assert!(decode(
            b"<!--<meta charset=utf-8>--><META charset='windows-1252'>a\xe7\xe3o",
            "",
            true
        )
        .ends_with("ação"))
    }
    #[test]
    fn precedence() {
        assert_eq!(
            decode(
                b"\xef\xbb\xbfcaf\xc3\xa9",
                "text/html;charset=windows-1252",
                true
            ),
            "café"
        );
        assert!(decode(
            b"<meta charset=utf-8>caf\xe9",
            "text/html;charset=windows-1252",
            true
        )
        .ends_with("café"))
    }
    #[test]
    fn international() {
        for (label, word) in [
            ("shift_jis", "日本語"),
            ("gbk", "中文"),
            ("windows-1251", "Привет"),
            ("windows-1256", "مرحبا"),
            ("euc-kr", "한국어"),
        ] {
            let s = format!("<meta charset={label}>{word}");
            let enc = Encoding::for_label(label.as_bytes()).unwrap();
            let (v, _, err) = enc.encode(&s);
            assert!(!err);
            assert_eq!(decode(&v, "", true), s)
        }
    }
}
