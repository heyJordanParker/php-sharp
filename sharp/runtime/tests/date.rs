use sharp_runtime::date::gmdate;
use sharp_runtime::date::is_in_database;
use sharp_runtime::date::timezone_identifiers_list;
use sharp_runtime::date::zone_of;

const EVERY_LETTER: &[u8] =
    b"d D j l N S w z W F m M n t L o X x Y y|a A B g G h H i s u v|e I O P p T Z|c|r|U \\Y \\\\ q";

fn date(format: &[u8], timestamp: i64) -> String {
    String::from_utf8_lossy(&gmdate(format, timestamp)).into_owned()
}

#[test]
fn gmdate_fills_in_every_letter() {
    let cases = [
        (
            0,
            "01 Thu 1 Thursday 4 st 4 0 01 January 01 Jan 1 31 0 1970 +1970 1970 1970 70|am AM 041 12 0 12 00 00 00 000000 000|UTC 0 +0000 +00:00 Z GMT 0|1970-01-01T00:00:00+00:00|Thu, 01 Jan 1970 00:00:00 +0000|0 Y \\ q",
        ),
        (
            -1,
            "31 Wed 31 Wednesday 3 st 3 364 01 December 12 Dec 12 31 0 1970 +1969 1969 1969 69|pm PM 041 11 23 11 23 59 59 000000 000|UTC 0 +0000 +00:00 Z GMT 0|1969-12-31T23:59:59+00:00|Wed, 31 Dec 1969 23:59:59 +0000|-1 Y \\ q",
        ),
        (
            -62_198_755_200,
            "01 Fri 1 Friday 5 st 5 0 53 January 01 Jan 1 31 0 -2 -0001 -0001 -0001 -1|am AM 041 12 0 12 00 00 00 000000 000|UTC 0 +0000 +00:00 Z GMT 0|-001-01-01T00:00:00+00:00|Fri, 01 Jan -001 00:00:00 +0000|-62198755200 Y \\ q",
        ),
        (
            -100_000_000_000,
            "15 Thu 15 Thursday 4 th 4 45 07 February 02 Feb 2 28 0 -1199 -1199 -1199 -1199 -99|pm PM 634 2 14 02 14 13 20 000000 000|UTC 0 +0000 +00:00 Z GMT 0|-1199-02-15T14:13:20+00:00|Thu, 15 Feb -1199 14:13:20 +0000|-100000000000 Y \\ q",
        ),
        (
            253_402_300_800,
            "01 Sat 1 Saturday 6 st 6 0 52 January 01 Jan 1 31 1 9999 +10000 +10000 10000 00|am AM 041 12 0 12 00 00 00 000000 000|UTC 0 +0000 +00:00 Z GMT 0|10000-01-01T00:00:00+00:00|Sat, 01 Jan 10000 00:00:00 +0000|253402300800 Y \\ q",
        ),
        (
            1_704_067_199,
            "31 Sun 31 Sunday 7 st 0 364 52 December 12 Dec 12 31 0 2023 +2023 2023 2023 23|pm PM 041 11 23 11 23 59 59 000000 000|UTC 0 +0000 +00:00 Z GMT 0|2023-12-31T23:59:59+00:00|Sun, 31 Dec 2023 23:59:59 +0000|1704067199 Y \\ q",
        ),
        (
            951_782_400,
            "29 Tue 29 Tuesday 2 th 2 59 09 February 02 Feb 2 29 1 2000 +2000 2000 2000 00|am AM 041 12 0 12 00 00 00 000000 000|UTC 0 +0000 +00:00 Z GMT 0|2000-02-29T00:00:00+00:00|Tue, 29 Feb 2000 00:00:00 +0000|951782400 Y \\ q",
        ),
    ];
    for (timestamp, expected) in cases {
        assert_eq!(date(EVERY_LETTER, timestamp), expected, "{timestamp}");
    }
}

#[test]
fn gmdate_writes_each_days_suffix() {
    let days = [1, 2, 3, 4, 11, 12, 13, 21, 22, 23, 31];
    let written: Vec<String> = days.iter().map(|day| date(b"jS", (day - 1) * 86_400)).collect();
    assert_eq!(written.join(" "), "1st 2nd 3rd 4th 11th 12th 13th 21st 22nd 23rd 31st");
}

#[test]
fn timezone_identifiers_list_names_the_zones_php_does() {
    let (current, every) = (timezone_identifiers_list(false), timezone_identifiers_list(true));
    assert_eq!((current.len(), every.len()), (419, 598));
    assert_eq!((current.first(), current.last()), (Some(&"Africa/Abidjan"), Some(&"UTC")));
    assert!(every.contains(&"US/Eastern") && !current.contains(&"US/Eastern"));
}

#[test]
fn a_zone_moves_the_time_and_names_itself() {
    use sharp_runtime::date::date;
    use sharp_runtime::date::mktime;
    use sharp_runtime::date::set_default_zone;
    use sharp_runtime::date::strtotime;

    assert!(set_default_zone(b"Europe/Sofia"));
    assert!(!set_default_zone(b"Nowhere/Town"));
    assert_eq!(date(b"Y-m-d H:i:s T P e", 0), b"1970-01-01 02:00:00 EET +02:00 Europe/Sofia");
    assert_eq!(strtotime(b"1970-01-02", 0), Ok(Some(79_200)));
    assert_eq!(strtotime(b"+1 week", 0), Ok(Some(604_800)));
    assert_eq!(strtotime(b"no time at all", 0), Ok(None));
    assert_eq!(mktime([Some(2), Some(0), Some(0), Some(1), Some(1), Some(70)], false), Some(0));
    assert!(set_default_zone(b"UTC"));
}

#[test]
fn a_changed_setting_changes_the_default_zone() {
    use sharp_runtime::date::default_zone;
    use sharp_runtime::ini::ini_restore;
    use sharp_runtime::ini::ini_set;

    assert_eq!(&*default_zone(), b"UTC");
    assert!(ini_set(b"date.timezone", b"Europe/Sofia").is_some());
    assert_eq!(&*default_zone(), b"Europe/Sofia");
    ini_restore(b"date.timezone");
    assert_eq!(&*default_zone(), b"UTC");
}

#[test]
fn a_parsed_date_holds_what_the_text_says() {
    let parsed = sharp_runtime::date::parse(None, b"2026-03-04 05:06:07.5 +02:00 next week");
    assert_eq!(parsed.len(), 16);
    let relative = sharp_runtime::value::Key::Text(sharp_runtime::value::Text::new(b"relative".to_vec()));
    assert!(parsed.get(&relative).is_some());
    assert_eq!(sharp_runtime::date::parse(Some(b"Y"), b"x").len(), 12);
}

/// What PHP 8.5's `DateTimeZone` of each name answers at 2026-07-01.
#[test]
fn a_zone_answers_as_php_does() {
    for (name, offset, rules, changes) in [
        ("Europe/Sofia", 10800, true, true),
        ("America/New_York", -14400, true, true),
        ("UTC", 0, true, false),
        ("+03:00", 10800, false, false),
        ("-18:00", -64800, false, false),
        ("EST", -18000, false, false),
    ] {
        let zone = zone_of(name.as_bytes(), 1_782_864_000).map(|zone| (zone.offset, zone.rules, zone.changes));
        assert_eq!(zone, Some((offset, rules, changes)), "{name}");
    }
    assert_eq!(zone_of(b"Nowhere", 0), None);
}

#[test]
fn the_database_has_a_name_as_it_is_written_and_with_rules() {
    for name in ["UTC", "Europe/Sofia", "EST5EDT", "US/Eastern"] {
        assert!(is_in_database(name.as_bytes()), "{name}");
    }
    for name in ["europe/sofia", "EST", "CEST", "+03:00", "Nowhere", "", "UTC\0"] {
        assert!(!is_in_database(name.as_bytes()), "{name}");
    }
}

#[test]
fn a_zone_asked_of_many_times_answers_as_one_asked_once() {
    const ZONES: [&[u8]; 9] = [
        b"Europe/Berlin",
        b"America/New_York",
        b"America/St_Johns",
        b"Asia/Kolkata",
        b"Africa/Casablanca",
        b"Australia/Lord_Howe",
        b"Antarctica/Troll",
        b"EST5EDT",
        b"Etc/GMT+5",
    ];
    // A day is less than the week a zone is asked ahead, and the years reach from before the first transition to past
    // the last one the database lists.
    let near = (0..40).map(|day| 1_743_000_000 + day * 40_000);
    let far = (0..60).map(|step| -4_000_000_000 + step * 157_000_003);
    let changes = [1_806_195_600, 1_806_195_599, 1_824_944_400, 1_824_944_399, i64::MAX / 4, -(1 << 50)];
    let times: Vec<i64> = near.chain(far).chain(changes).collect();
    for zone in ZONES {
        let alone = |at: i64| std::thread::spawn(move || zone_of(zone, at)).join().ok().flatten();
        let expected: Vec<_> = times.iter().map(|&at| alone(at)).collect();
        for _ in 0..2 {
            let kept: Vec<_> = times.iter().map(|&at| zone_of(zone, at)).collect();
            assert_eq!(kept, expected, "{}", String::from_utf8_lossy(zone));
        }
        let back: Vec<_> = times.iter().rev().map(|&at| zone_of(zone, at)).collect();
        assert!(back.iter().rev().eq(&expected), "{}", String::from_utf8_lossy(zone));
    }
}
