#![allow(clippy::unwrap_used)]

use crate::{
    formatter::format::{format_number_with_date_system, parse_formatted_number},
    locale::{get_default_locale, Locale},
    types::DateSystem,
};

fn en() -> &'static Locale {
    get_default_locale()
}

fn shown(value: f64, format: &str, date_system: DateSystem) -> String {
    format_number_with_date_system(value, format, en(), date_system).text
}

fn typed(text: &str, date_system: DateSystem) -> Result<f64, String> {
    parse_formatted_number(text, &[], en(), date_system).map(|(value, _)| value)
}

#[test]
fn a_1904_serial_shows_the_day_it_counts_from_1_january_1904() {
    let date1904 = DateSystem::Date1904;
    assert_eq!(shown(0.0, "m/d/yyyy", date1904), "1/1/1904");
    assert_eq!(shown(0.0, "dddd", date1904), "Friday");
    assert_eq!(shown(42_369.0, "m/d/yyyy", date1904), "1/1/2020");
    assert_eq!(
        shown(42_369.75, "m/d/yyyy h:mm", date1904),
        "1/1/2020 18:00"
    );
    assert_eq!(shown(2_957_003.0, "m/d/yyyy", date1904), "12/31/9999");
    assert_eq!(
        shown(43_831.0, "m/d/yyyy", DateSystem::Date1900),
        "1/1/2020"
    );
}

// The fictitious 29 February 1900 exists only in the 1900 system; 1904 is a real leap year.
#[test]
fn the_1900_leap_year_quirk_does_not_reach_the_1904_system() {
    assert_eq!(shown(59.0, "m/d/yyyy", DateSystem::Date1904), "2/29/1904");
    assert_eq!(shown(60.0, "m/d/yyyy", DateSystem::Date1904), "3/1/1904");
    assert_eq!(shown(60.0, "m/d/yyyy", DateSystem::Date1900), "2/29/1900");
    assert_eq!(shown(0.0, "m/d/yyyy", DateSystem::Date1900), "1/0/1900");
}

// Deliberate: Excel shows a negative date or time of the 1904 system as its size after a
// minus sign, and has no date to show for it in the 1900 system.
#[test]
fn a_negative_1904_date_shows_its_size_after_a_minus_sign() {
    let date1904 = DateSystem::Date1904;
    assert_eq!(shown(-1.0, "m/d/yyyy", date1904), "-1/2/1904");
    assert_eq!(shown(-0.25, "h:mm", date1904), "-6:00");
    assert_eq!(shown(-1.5, "[h]:mm", date1904), "-36:00");
    assert_eq!(shown(-1.0, "m/d/yyyy;m/d/yyyy", date1904), "1/2/1904");
    let in_1900 = format_number_with_date_system(-1.0, "m/d/yyyy", en(), DateSystem::Date1900);
    assert!(in_1900.error.is_some());
}

#[test]
fn a_time_alone_shows_the_same_in_both_systems() {
    for date_system in [DateSystem::Date1900, DateSystem::Date1904] {
        assert_eq!(shown(0.25, "h:mm", date_system), "6:00");
        assert_eq!(shown(1.5, "[h]:mm", date_system), "36:00");
    }
}

#[test]
fn a_typed_date_gets_the_serial_of_the_workbook_date_system() {
    assert_eq!(typed("1/1/2020", DateSystem::Date1904), Ok(42_369.0));
    assert_eq!(typed("1/1/1904", DateSystem::Date1904), Ok(0.0));
    assert_eq!(typed("2/29/1904", DateSystem::Date1904), Ok(59.0));
    assert_eq!(typed("1/1/2020", DateSystem::Date1900), Ok(43_831.0));
    assert_eq!(typed("1/1/1904", DateSystem::Date1900), Ok(1_462.0));
    // Excel keeps a day before the first one of the system as text.
    assert!(typed("12/31/1903", DateSystem::Date1904).is_err());
    assert!(typed("12/31/1903", DateSystem::Date1900).is_ok());
}

#[test]
fn a_typed_date_shows_back_as_typed_in_both_systems() {
    for date_system in [DateSystem::Date1900, DateSystem::Date1904] {
        for text in [
            "1/1/1904",
            "2/29/1904",
            "3/1/1904",
            "7/4/1976",
            "12/31/9999",
        ] {
            let serial = typed(text, date_system).unwrap();
            assert_eq!(
                shown(serial, "m/d/yyyy", date_system),
                text,
                "{date_system:?}"
            );
        }
    }
}
