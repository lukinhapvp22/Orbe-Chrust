// Copyright 2013 The Chromium Authors. See LICENSE-Chromium.
// Query and Ref byte cases from url/url_canon_unittest.cc.
#[test]
fn query_cases_0() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"foo=bar", false);
    assert_eq!(dst, "?foo=bar");
}
#[test]
fn query_cases_1() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"as?df", false);
    assert_eq!(dst, "?as?df");
}
#[test]
fn query_cases_2() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"as#df", false);
    assert_eq!(dst, "?as%23df");
}
#[test]
fn query_cases_3() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"\x02hello\x7f bye", false);
    assert_eq!(dst, "?%02hello%7F%20bye");
}
#[test]
fn query_cases_4() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"%40%41123", false);
    assert_eq!(dst, "?%40%41123");
}
#[test]
fn query_cases_5() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"q=\xe4\xbd\xa0\xe5\xa5\xbd", false);
    assert_eq!(dst, "?q=%E4%BD%A0%E5%A5%BD");
}
#[test]
fn query_cases_6() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"q=\xed\xed", false);
    assert_eq!(dst, "?q=%EF%BF%BD%EF%BF%BD");
}
#[test]
fn query_cases_7() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"q=<asdf>", false);
    assert_eq!(dst, "?q=%3Casdf%3E");
}
#[test]
fn query_cases_8() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"q=\"asdf\"", false);
    assert_eq!(dst, "?q=%22asdf%22");
}
#[test]
fn ref_cases_0() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"hello!", true);
    assert_eq!(dst, "#hello!");
}
#[test]
fn ref_cases_1() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"hello, world", true);
    assert_eq!(dst, "#hello,%20world");
}
#[test]
fn ref_cases_2() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"hello,\"world", true);
    assert_eq!(dst, "#hello,%22world");
}
#[test]
fn ref_cases_3() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"hello,<world", true);
    assert_eq!(dst, "#hello,%3Cworld");
}
#[test]
fn ref_cases_4() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"hello,>world", true);
    assert_eq!(dst, "#hello,%3Eworld");
}
#[test]
fn ref_cases_5() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"hello,`world", true);
    assert_eq!(dst, "#hello,%60world");
}
#[test]
fn ref_cases_6() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"\xc2\xa9", true);
    assert_eq!(dst, "#%C2%A9");
}
#[test]
fn ref_cases_7() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"\xF0\x90\x8C\x80ss", true);
    assert_eq!(dst, "#%F0%90%8C%80ss");
}
#[test]
fn ref_cases_8() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"%41%a", true);
    assert_eq!(dst, "#%41%a");
}
#[test]
fn ref_cases_9() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"\xc2", true);
    assert_eq!(dst, "#%EF%BF%BD");
}
#[test]
fn ref_cases_10() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"a\xef\xb7\x90", true);
    assert_eq!(dst, "#a%EF%B7%90");
}
#[test]
fn ref_cases_11() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"asdf#qwer", true);
    assert_eq!(dst, "#asdf#qwer");
}
#[test]
fn ref_cases_12() {
    let mut dst = String::new();
    append_suffix(&mut dst, b"#asdf", true);
    assert_eq!(dst, "##asdf");
}
