use super::*;

#[test]
fn a_period_is_read_and_written_the_way_people_write_it() {
    for (text, seconds, written) in [
        ("90s", 90, "90s"),
        ("30m", 1_800, "30m"),
        ("24h", 86_400, "1d"),
        ("7d", 604_800, "7d"),
        ("120s", 120, "2m"),
    ] {
        let period: Period = text.parse().expect("test: a period");
        assert_eq!(period.as_secs(), seconds);
        assert_eq!(period.to_string(), written);
    }
    for text in [
        "",
        "0s",
        "10",
        "h",
        "-1d",
        "1.5h",
        "99999999999999999999d",
        "213503982334602d",
    ] {
        assert!(text.parse::<Period>().is_err(), "{text}");
    }
}
