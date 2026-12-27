// Copyright 2012 The Chromium Authors
// Port of selected sniffers from net/base/mime_sniffer.cc. See LICENSE-Chromium.
// Used only when an HTTP response does not declare its media type.
const TAGS: &[&[u8]] = &[
    b"<!DOCTYPE html",
    b"<script",
    b"<html",
    b"<!--",
    b"<head",
    b"<iframe",
    b"<h1",
    b"<div",
    b"<font",
    b"<table",
    b"<a",
    b"<style",
    b"<title",
    b"<b",
    b"<body",
    b"<br",
    b"<p",
];
const SIGNATURES: &[(&[u8], &str)] = &[
    (b"%PDF-", "application/pdf"),
    (b"%!PS-Adobe-", "application/postscript"),
    (b"GIF87a", "image/gif"),
    (b"GIF89a", "image/gif"),
    (b"\x89PNG\x0D\x0A\x1A\x0A", "image/png"),
    (b"\xFF\xD8\xFF", "image/jpeg"),
    (b"BM", "image/bmp"),
    (b"#!", "text/plain"),
    (b"%!", "text/plain"),
    (b"From", "text/plain"),
    (b">From", "text/plain"),
    (b"\x1F\x8B\x08", "application/x-gzip"),
    (b"\x2E\x52\x4D\x46", "audio/x-pn-realaudio"),
    (
        b"\x30\x26\xB2\x75\x8E\x66\xCF\x11\xA6\xD9\x00\xAA\x00\x62\xCE\x6C",
        "video/x-ms-asf",
    ),
    (b"I I", "image/tiff"),
    (b"II*", "image/tiff"),
    (b"MM\x00*", "image/tiff"),
    (b"ID3", "audio/mpeg"),
    (b"RIFF....WEBPVP", "image/webp"),
    (b"\x1A\x45\xDF\xA3", "video/webm"),
    (b"PK\x03\x04", "application/zip"),
    (b"Rar!\x1A\x07\x00", "application/x-rar-compressed"),
    (b"\xD7\xCD\xC6\x9A", "application/x-msmetafile"),
    (b"MZ", "application/octet-stream"),
];
pub(crate) fn is_javascript_mime(value: &str) -> bool {
    [
        "application/ecmascript", "application/javascript", "application/x-ecmascript", "application/x-javascript",
        "text/ecmascript", "text/javascript", "text/javascript1.0", "text/javascript1.1", "text/javascript1.2",
        "text/javascript1.3", "text/javascript1.4", "text/javascript1.5", "text/jscript", "text/livescript",
        "text/x-ecmascript", "text/x-javascript",
    ].iter().any(|mime| value.eq_ignore_ascii_case(mime))
}
fn binary(bytes: &[u8]) -> bool {
    const MASK: u32 = !((1 << 9) | (1 << 10) | (1 << 12) | (1 << 13) | (1 << 27));
    bytes.iter().any(|&b| b < 32 && (1u32 << b) & MASK != 0)
}
pub fn detect(bytes: &[u8]) -> &'static str {
    let lead = bytes[..bytes.len().min(512)].trim_ascii_start();
    if lead.starts_with(b"<?xml") {
        return "text/xml";
    }
    if TAGS.iter().any(|tag| {
        lead.get(..tag.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(tag))
    }) {
        return "text/html";
    }
    for &(sig, mime) in SIGNATURES {
        if bytes.len() >= sig.len() && sig.iter().zip(bytes).all(|(&a, &b)| a == b'.' || a == b) {
            return mime;
        }
    }
    if bytes.starts_with(b"\xFE\xFF")
        || bytes.starts_with(b"\xFF\xFE")
        || bytes.starts_with(b"\xEF\xBB\xBF")
    {
        return "text/plain";
    }
    if binary(&bytes[..bytes.len().min(1024)]) {
        "application/octet-stream"
    } else {
        "text/plain"
    }
}
#[cfg(test)]
mod tests {
    // Copyright 2011 The Chromium Authors. Cases based on mime_sniffer_unittest.cc.
    use super::*;
    #[test]
    fn javascript_mime_types_include_legacy_essences() {
        for mime in ["text/javascript", "TEXT/JAVASCRIPT1.5", "application/x-javascript", "text/jscript", "text/livescript"] {
            assert!(is_javascript_mime(mime), "{mime}");
        }
        for mime in ["text/plain", "application/json", "text/javascript; charset=utf-8", ""] {
            assert!(!is_javascript_mime(mime), "{mime}");
        }
    }
    #[test]
    fn all_byte_values() {
        for b in 0..=255u8 {
            assert_eq!(binary(&[b]), matches!(b,0..=8|11|14..=26|28..=31))
        }
        for s in [b"\x01__", b"__\x03", b"_\x02_"] {
            assert!(binary(s))
        }
    }
    #[test]
    fn format_samples() {
        assert_eq!(detect(b"RIFF\xee\x81\0\0WEBPVP8L"), "image/webp");
        assert_eq!(detect(b"RIFF\xee\x81\0\0WEBPVP8X"), "image/webp");
        assert_eq!(detect(b"%PDF-1.7"), "application/pdf");
        assert_eq!(detect(b"\x89PNG\r\n\x1a\n"), "image/png");
        assert_eq!(detect(b"\xff\xfeX\0"), "text/plain");
        assert_eq!(detect(b"\t\n <!doctype HTML>"), "text/html");
        assert_eq!(detect(b" <?xml"), "text/xml");
        assert_eq!(detect(b"texto"), "text/plain");
        assert_eq!(detect(b"\x00xyz"), "application/octet-stream")
    }
    #[test]
    fn boundaries() {
        let mut bytes = vec![32; 512];
        bytes.extend_from_slice(b"<div>");
        assert_eq!(detect(&bytes), "text/plain");
        let mut bytes = vec![32; 1024];
        bytes.push(0);
        assert_eq!(detect(&bytes), "text/plain")
    }
}
