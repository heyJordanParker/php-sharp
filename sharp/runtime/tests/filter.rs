use std::net::Ipv4Addr;
use std::str::FromStr;

use sharp_runtime::filter::boolean;
use sharp_runtime::filter::email;
use sharp_runtime::filter::hostname;
use sharp_runtime::filter::ip;
use sharp_runtime::filter::url;

#[test]
fn boolean_reads_the_words_php_reads() {
    let cases: [(&str, Option<bool>); 9] = [
        ("1", Some(true)),
        (" Yes\n", Some(true)),
        ("oN", Some(true)),
        ("FALSE", Some(false)),
        ("off", Some(false)),
        ("", Some(false)),
        ("2", None),
        ("yes!", None),
        ("\x0Ctrue", None),
    ];
    for (text, expected) in cases {
        assert_eq!(boolean(text.as_bytes()), expected, "{text:?}");
    }
}

#[test]
fn ip_takes_both_versions_of_an_address() {
    for valid in ["0.0.0.0", "255.255.255.255", "::", "::1", "2001:db8::8a2e:370:7334", "::ffff:192.0.2.1"] {
        assert!(ip(valid.as_bytes(), 0), "{valid}");
    }
    for invalid in ["", "1.2.3", "1.2.3.4.5", "256.1.1.1", "01.2.3.4", ":1", "1::2::3", "12345::", "1:2:3:4:5:6:7"] {
        assert!(!ip(invalid.as_bytes(), 0), "{invalid}");
    }
}

#[test]
fn ip_reads_an_address_of_ipv4_as_the_standard_library_does() {
    let octets =
        ["", "0", "00", "05", "1", "9", "10", "99", "100", "199", "200", "249", "250", "255", "256", "300", "1a"];
    for first in octets {
        for last in octets {
            for text in [
                format!("{first}.1.2.{last}"),
                format!("1.{first}.{last}.2"),
                format!("{first}.{last}.1"),
                format!("1.2.3.{first}.{last}"),
                format!("1.2.3.{first}{last}"),
                format!("1..2.{first}.{last}"),
            ] {
                assert_eq!(ip(text.as_bytes(), 0), Ipv4Addr::from_str(&text).is_ok(), "{text}");
            }
        }
    }
}

#[test]
fn hostname_takes_labels_that_start_and_end_with_a_letter_or_a_digit() {
    let long = format!("{}.com", "a".repeat(64));
    for valid in ["localhost", "a-b.example.com.", "xn--bcher-kva.de", "1.2.3.4"] {
        assert!(hostname(valid.as_bytes()), "{valid}");
    }
    for invalid in ["", "-a.com", "a-.com", "a..com", "a_b.com", long.as_str()] {
        assert!(!hostname(invalid.as_bytes()), "{invalid}");
    }
}

#[test]
fn hostname_reads_a_high_byte_as_the_c_library_does() {
    assert_eq!(hostname(b"a\xC3.com"), cfg!(target_vendor = "apple"));
}

#[test]
fn email_takes_the_addresses_php_takes() {
    for valid in ["jo@example.com", "\"ab\"@example.com", "a.b+c@sub.example.org", "a@[192.0.2.1]"] {
        assert!(email(valid.as_bytes()), "{valid}");
    }
    for invalid in ["", "a@b", "a..b@example.com", "\"a b\"@example.com", "a@-example.com", "né@example.com"] {
        assert!(!email(invalid.as_bytes()), "{invalid}");
    }
}

#[test]
fn url_needs_a_scheme_and_a_host_it_can_read() {
    for valid in [
        "http://localhost",
        "https://user:p%40@example.com:8080/a?b#c",
        "http://[::1]:80/",
        "mailto:jo@example.com",
        "file:///etc/hosts",
        "ftp://under_score/",
    ] {
        assert!(url(valid.as_bytes()), "{valid}");
    }
    for invalid in [
        "",
        "example.com",
        "//example.com",
        "http://",
        "http:/a",
        "http://under_score/",
        "http://a b.com/",
        "http://example.com:65536/",
        "http://us[er@example.com/",
    ] {
        assert!(!url(invalid.as_bytes()), "{invalid}");
    }
}

#[test]
fn numbers_are_read_as_the_int_and_float_filters_read_them() {
    use sharp_runtime::filter::ALLOW_HEX;
    use sharp_runtime::filter::ALLOW_OCTAL;
    use sharp_runtime::filter::ALLOW_THOUSAND;
    use sharp_runtime::filter::float;
    use sharp_runtime::filter::int;

    assert_eq!(int(b" -42\n", 0), Some(-42));
    assert_eq!(int(b"-9223372036854775808", 0), Some(i64::MIN));
    assert_eq!(int(b"9223372036854775808", 0), None);
    assert_eq!(int(b"012", 0), None);
    assert_eq!(int(b"012", ALLOW_OCTAL), Some(10));
    assert_eq!(int(b"0x1A", ALLOW_HEX), Some(26));
    assert_eq!(float(b"1,234.5e1", ALLOW_THOUSAND, b'.', b"',."), Some(12345.0));
    assert_eq!(float(b"1,23.5", ALLOW_THOUSAND, b'.', b"',."), None);
    assert_eq!(float(b"1e", 0, b'.', b""), None);
}

#[test]
fn ip_flags_leave_out_the_ranges_set_aside() {
    let no_private = 0x0080_0000;
    let global = 0x2000_0000;

    assert!(!ip(b"192.168.0.1", no_private));
    assert!(ip(b"8.8.8.8", no_private | global));
    assert!(!ip(b"127.0.0.1", global));
    assert!(!ip(b"::1", 0x0040_0000));
    assert!(!ip(b"8.8.8.8", 0x0020_0000));
}
