// Copyright 2013 The Chromium Authors. See LICENSE-Chromium.
// Adapted byte cases from URLCanonTest.SpecialPath in url/url_canon_unittest.cc.
#[test]
fn path_00() {
    assert_eq!(special_path(b"/././foo"), "/foo")
}
#[test]
fn path_01() {
    assert_eq!(special_path(b"/./.foo"), "/.foo")
}
#[test]
fn path_02() {
    assert_eq!(special_path(b"/foo/."), "/foo/")
}
#[test]
fn path_03() {
    assert_eq!(special_path(b"/foo/./"), "/foo/")
}
#[test]
fn path_04() {
    assert_eq!(special_path(b"/foo/bar/.."), "/foo/")
}
#[test]
fn path_05() {
    assert_eq!(special_path(b"/foo/bar/../"), "/foo/")
}
#[test]
fn path_06() {
    assert_eq!(special_path(b"/foo/..bar"), "/foo/..bar")
}
#[test]
fn path_07() {
    assert_eq!(special_path(b"/foo/bar/../ton"), "/foo/ton")
}
#[test]
fn path_08() {
    assert_eq!(special_path(b"/foo/bar/../ton/../../a"), "/a")
}
#[test]
fn path_09() {
    assert_eq!(special_path(b"/foo/../../.."), "/")
}
#[test]
fn path_10() {
    assert_eq!(special_path(b"/foo/../../../ton"), "/ton")
}
#[test]
fn path_11() {
    assert_eq!(special_path(b"/foo/%2e"), "/foo/")
}
#[test]
fn path_12() {
    assert_eq!(special_path(b"/foo/%2e%2"), "/foo/%2e%2")
}
#[test]
fn path_13() {
    assert_eq!(special_path(b"/foo/%2e./%2e%2e/.%2e/%2e.bar"), "/%2e.bar")
}
#[test]
fn path_14() {
    assert_eq!(special_path(b"/foo%2Ebar"), "/foo%2Ebar")
}
#[test]
fn path_15() {
    assert_eq!(special_path(b"/foo%2ehtml"), "/foo%2ehtml")
}
#[test]
fn path_16() {
    assert_eq!(special_path(b"////../.."), "//")
}
#[test]
fn path_17() {
    assert_eq!(special_path(b"/foo"), "/foo")
}
#[test]
fn path_18() {
    assert_eq!(special_path(b"/%20foo"), "/%20foo")
}
#[test]
fn path_19() {
    assert_eq!(special_path(b"/foo%"), "/foo%")
}
#[test]
fn path_20() {
    assert_eq!(special_path(b"/foo%2"), "/foo%2")
}
#[test]
fn path_21() {
    assert_eq!(special_path(b"/foo%2zbar"), "/foo%2zbar")
}
#[test]
fn path_22() {
    assert_eq!(special_path(b"/foo%2\xc2\xa9zbar"), "/foo%2%C2%A9zbar")
}
#[test]
fn path_23() {
    assert_eq!(special_path(b"/foo%41%7a"), "/foo%41%7a")
}
#[test]
fn path_24() {
    assert_eq!(special_path(b"/foo\x09\x91%91"), "/foo%09%91%91")
}
#[test]
fn path_25() {
    assert_eq!(special_path(b"/foo%00%51"), "/foo%00%51")
}
#[test]
fn path_26() {
    assert_eq!(special_path(b"/(%28:%3A%29)"), "/(%28:%3A%29)")
}
#[test]
fn path_27() {
    assert_eq!(special_path(b"/%3A%3a%3C%3c"), "/%3A%3a%3C%3c")
}
#[test]
fn path_28() {
    assert_eq!(special_path(b"/foo\tbar"), "/foo%09bar")
}
#[test]
fn path_29() {
    assert_eq!(special_path(b"/foo#bar"), "/foo%23bar")
}
#[test]
fn path_30() {
    assert_eq!(
        special_path(b"/%7Ffp3%3Eju%3Dduvgw%3Dd"),
        "/%7Ffp3%3Eju%3Dduvgw%3Dd"
    )
}
#[test]
fn path_31() {
    assert_eq!(special_path(b"/@asdf%40"), "/@asdf%40")
}
#[test]
fn path_32() {
    assert_eq!(special_path(b"/%A%42"), "/%A%42")
}
#[test]
fn path_33() {
    assert_eq!(special_path(b"/%%41B"), "/%%41B")
}
#[test]
fn path_34() {
    assert_eq!(special_path(b"/%%41%42"), "/%%41%42")
}
#[test]
fn path_35() {
    assert_eq!(special_path(b"/%%41"), "/%%41")
}
#[test]
fn path_36() {
    assert_eq!(special_path(b"/%%470"), "/%%470")
}
#[test]
fn path_37() {
    assert_eq!(special_path(b"/%%2D%41"), "/%%2D%41")
}
#[test]
fn path_38() {
    assert_eq!(
        special_path(b"/\xe4\xbd\xa0\xe5\xa5\xbd\xe4\xbd\xa0\xe5\xa5\xbd"),
        "/%E4%BD%A0%E5%A5%BD%E4%BD%A0%E5%A5%BD"
    )
}
#[test]
fn path_39() {
    assert_eq!(special_path(b"/\xef\xb7\x90zyx"), "/%EF%B7%90zyx")
}
#[test]
fn path_40() {
    assert_eq!(special_path(b""), "/")
}
#[test]
fn path_41() {
    assert_eq!(special_path(b"\\a\\b"), "/a/b")
}
#[test]
fn path_42() {
    assert_eq!(special_path(b"/a\\..\\b"), "/b")
}
#[test]
fn path_43() {
    assert_eq!(special_path(b"/a\\.\\b"), "/a/b")
}
#[test]
fn path_44() {
    assert_eq!(special_path(b"/ab\0c"), "/ab%00c")
}
