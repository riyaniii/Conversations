use jiff::civil::Date;
use jiff::{Timestamp, Zoned};

use crate::i18n::Locale;

pub fn international_phone(input: &str) -> Option<String> {
    let input = input.trim();
    let input = input.strip_prefix('+').unwrap_or(input);
    let mut digits = String::new();
    let mut bracket = false;
    for character in input.chars() {
        match character {
            '0'..='9' => digits.push(character),
            ' ' | '-' => {}
            '(' if !bracket => bracket = true,
            ')' if bracket => bracket = false,
            _ => return None,
        }
    }
    (!bracket && (7..=15).contains(&digits.len()) && !digits.starts_with('0')).then_some(digits)
}

pub fn image_uri(path: &std::path::Path) -> String {
    image_uri_for_platform(&path.to_string_lossy(), cfg!(windows))
}

fn image_uri_for_platform(path: &str, windows: bool) -> String {
    format!("file://{}{path}", if windows { "/" } else { "" })
}

fn zone() -> jiff::tz::TimeZone {
    #[cfg(test)]
    if let Some(clock) = fixed_clock::get() {
        return clock.zone;
    }
    jiff::tz::TimeZone::system()
}

fn zoned(unix_seconds: i64) -> Option<Zoned> {
    let timestamp = Timestamp::from_second(unix_seconds).ok()?;
    Some(timestamp.to_zoned(zone()))
}

pub fn today() -> Date {
    #[cfg(test)]
    if let Some(when) = fixed_clock::get().and_then(|clock| zoned(clock.now)) {
        return when.date();
    }
    Zoned::now().date()
}

pub fn twelve_hour_clock() -> bool {
    #[cfg(test)]
    if let Some(clock) = fixed_clock::get() {
        return clock.twelve_hour;
    }
    static TWELVE_HOUR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TWELVE_HOUR.get_or_init(clock_preference::twelve_hour)
}

fn pattern_is_twelve_hour(pattern: &str) -> bool {
    if pattern.contains('%') {
        return ["%I", "%l", "%r", "%p"]
            .iter()
            .any(|field| pattern.contains(field));
    }
    let mut quoted = false;
    for character in pattern.chars() {
        match character {
            '\'' => quoted = !quoted,
            'h' | 'K' if !quoted => return true,
            _ => {}
        }
    }
    false
}

#[cfg(target_os = "linux")]
mod clock_preference {
    pub fn twelve_hour() -> bool {
        gnome().unwrap_or_else(locale)
    }

    fn gnome() -> Option<bool> {
        None
    }

    pub(super) fn clock_format(value: Option<&str>) -> Option<bool> {
        match value? {
            "12h" => Some(true),
            "24h" => Some(false),
            _ => None,
        }
    }

    fn locale() -> bool {
        unsafe {
            let locale = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
            if locale.is_null() {
                return false;
            }
            let format = libc::nl_langinfo_l(libc::T_FMT, locale);
            let twelve = !format.is_null()
                && super::pattern_is_twelve_hour(
                    &std::ffi::CStr::from_ptr(format).to_string_lossy(),
                );
            libc::freelocale(locale);
            twelve
        }
    }
}

#[cfg(target_os = "macos")]
mod clock_preference {
    use objc2_foundation::{NSDateFormatter, NSLocale, NSString};

    pub fn twelve_hour() -> bool {
        let locale = NSLocale::currentLocale();
        NSDateFormatter::dateFormatFromTemplate_options_locale(
            &NSString::from_str("j"),
            0,
            Some(&locale),
        )
        .is_some_and(|pattern| super::pattern_is_twelve_hour(&pattern.to_string()))
    }
}

#[cfg(windows)]
mod clock_preference {
    use windows_sys::Win32::Globalization::{GetLocaleInfoEx, LOCALE_STIMEFORMAT};

    pub fn twelve_hour() -> bool {
        let mut buffer = [0u16; 80];
        let written = unsafe {
            GetLocaleInfoEx(
                std::ptr::null(),
                LOCALE_STIMEFORMAT,
                buffer.as_mut_ptr(),
                buffer.len() as i32,
            )
        };
        written > 0
            && super::pattern_is_twelve_hour(&String::from_utf16_lossy(
                &buffer[..written as usize - 1],
            ))
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod clock_preference {
    pub fn twelve_hour() -> bool {
        false
    }
}

fn hour_minute(when: &Zoned) -> String {
    time_of_day(when.hour(), when.minute(), twelve_hour_clock())
}

fn time_of_day(hour: i8, minute: i8, twelve_hour: bool) -> String {
    if twelve_hour {
        let (hour, meridiem) = match hour {
            0 => (12, "AM"),
            1..=11 => (hour, "AM"),
            12 => (12, "PM"),
            _ => (hour - 12, "PM"),
        };
        format!("{hour}:{minute:02} {meridiem}")
    } else {
        format!("{hour:02}:{minute:02}")
    }
}

pub fn clock(unix_seconds: i64) -> String {
    zoned(unix_seconds)
        .map(|when| hour_minute(&when))
        .unwrap_or_default()
}

pub fn copy_stamp(unix_seconds: i64) -> String {
    zoned(unix_seconds)
        .map(|when| {
            format!(
                "{}:{:02}, {}/{}/{}",
                when.hour(),
                when.minute(),
                when.month(),
                when.day(),
                when.year()
            )
        })
        .unwrap_or_default()
}

pub fn chat_stamp(locale: Locale, unix_seconds: i64) -> String {
    let Some(when) = zoned(unix_seconds) else {
        return String::new();
    };
    stamp_relative_to(locale, when.date(), today(), &when)
}

fn stamp_relative_to(locale: Locale, date: Date, today: Date, when: &Zoned) -> String {
    let days = today
        .since(date)
        .map(|span| span.get_days())
        .unwrap_or(i32::MAX);
    match days {
        0 => hour_minute(when),
        1 => crate::i18n::gettext(locale, "Yesterday").into_owned(),
        2..=6 => weekday_name(locale, date.weekday()),
        _ => short_date(locale, date),
    }
}

pub fn editor_names(name: &str, first: Option<&str>) -> (String, String) {
    let name = name.trim();
    if let Some(first) = first.map(str::trim).filter(|first| !first.is_empty())
        && let Some(rest) = name.strip_prefix(first)
        && (rest.is_empty() || rest.starts_with(char::is_whitespace))
    {
        return (first.to_owned(), rest.trim().to_owned());
    }
    (name.to_owned(), String::new())
}

pub fn moment_stamp(locale: Locale, unix_seconds: i64) -> String {
    let Some(when) = zoned(unix_seconds) else {
        return String::new();
    };
    let time = hour_minute(&when);
    let days = today()
        .since(when.date())
        .map(|span| span.get_days())
        .unwrap_or(i32::MAX);
    match days {
        0 => time,
        1 => crate::i18n::gettext(locale, "Yesterday at {time}").replace("{time}", &time),
        2..=6 => crate::i18n::gettext(locale, "{weekday} at {time}")
            .replace("{weekday}", &weekday_name(locale, when.date().weekday()))
            .replace("{time}", &time),
        _ => crate::i18n::gettext(locale, "{date} at {time}")
            .replace("{date}", &short_date(locale, when.date()))
            .replace("{time}", &time),
    }
}

pub fn disappearing_line(locale: Locale, seconds: Option<u32>) -> Option<String> {
    let seconds = seconds?;
    let label = crate::i18n::gettext(locale, "Disappearing messages");
    Some(format!("{label}: {}", disappearing_value(locale, seconds)))
}

pub fn disappearing_value(locale: Locale, seconds: u32) -> String {
    use crate::i18n::gettext;
    match seconds {
        0 => gettext(locale, "Off").into_owned(),
        86_400 => gettext(locale, "24 hours").into_owned(),
        604_800 => gettext(locale, "7 days").into_owned(),
        7_776_000 => gettext(locale, "90 days").into_owned(),
        _ => format!("{seconds}s"),
    }
}

pub fn disappearing_change(locale: Locale, name: &str, seconds: u32) -> String {
    use crate::i18n::gettext;
    if seconds == 0 {
        gettext(locale, "{name} turned off disappearing messages").replace("{name}", name)
    } else {
        gettext(
            locale,
            "{name} changed the disappearing messages setting to {duration}",
        )
        .replace("{name}", name)
        .replace("{duration}", &disappearing_value(locale, seconds))
    }
}

pub fn last_seen(locale: Locale, unix_seconds: i64) -> String {
    let Some(when) = zoned(unix_seconds) else {
        return String::new();
    };
    last_seen_relative_to(locale, today(), &when)
}

fn last_seen_relative_to(locale: Locale, today: Date, when: &Zoned) -> String {
    use crate::i18n::gettext;
    let date = when.date();
    let time = hour_minute(when);
    let days = today
        .since(date)
        .map(|span| span.get_days())
        .unwrap_or(i32::MAX);
    match days {
        ..=0 => gettext(locale, "last seen today at {time}").replace("{time}", &time),
        1 => gettext(locale, "last seen yesterday at {time}").replace("{time}", &time),
        2..=6 => {
            let weekday = weekday_name(locale, date.weekday());
            let weekday = match locale {
                Locale::English | Locale::German => weekday,
                _ => weekday.to_lowercase(),
            };
            gettext(locale, "last seen {weekday} at {time}")
                .replace("{weekday}", &weekday)
                .replace("{time}", &time)
        }
        _ => gettext(locale, "last seen {date}").replace("{date}", &short_date(locale, date)),
    }
}

pub fn day_label(locale: Locale, unix_seconds: i64) -> String {
    let Some(when) = zoned(unix_seconds) else {
        return String::new();
    };
    let date = when.date();
    let today = today();
    let days = today
        .since(date)
        .map(|span| span.get_days())
        .unwrap_or(i32::MAX);
    match days {
        0 => crate::i18n::gettext(locale, "Today").into_owned(),
        1 => crate::i18n::gettext(locale, "Yesterday").into_owned(),
        2..=6 => weekday_name(locale, date.weekday()),
        _ => long_date(locale, date),
    }
}

pub fn day_key(unix_seconds: i64) -> Option<Date> {
    zoned(unix_seconds).map(|when| when.date())
}

pub fn day_bounds(date: Date) -> Option<(i64, i64)> {
    day_bounds_in(date, &zone())
}

fn day_bounds_in(date: Date, zone: &jiff::tz::TimeZone) -> Option<(i64, i64)> {
    let start = date.to_zoned(zone.clone()).ok()?.start_of_day().ok()?;
    let end = date
        .tomorrow()
        .ok()?
        .to_zoned(zone.clone())
        .ok()?
        .start_of_day()
        .ok()?;
    Some((start.timestamp().as_second(), end.timestamp().as_second()))
}

fn weekday_name(locale: Locale, weekday: jiff::civil::Weekday) -> String {
    use crate::i18n::gettext;
    match weekday {
        jiff::civil::Weekday::Monday => gettext(locale, "Monday"),
        jiff::civil::Weekday::Tuesday => gettext(locale, "Tuesday"),
        jiff::civil::Weekday::Wednesday => gettext(locale, "Wednesday"),
        jiff::civil::Weekday::Thursday => gettext(locale, "Thursday"),
        jiff::civil::Weekday::Friday => gettext(locale, "Friday"),
        jiff::civil::Weekday::Saturday => gettext(locale, "Saturday"),
        jiff::civil::Weekday::Sunday => gettext(locale, "Sunday"),
    }
    .into_owned()
}

fn month_name(locale: Locale, month: i8) -> String {
    use crate::i18n::gettext;
    match month {
        1 => gettext(locale, "January"),
        2 => gettext(locale, "February"),
        3 => gettext(locale, "March"),
        4 => gettext(locale, "April"),
        5 => gettext(locale, "May"),
        6 => gettext(locale, "June"),
        7 => gettext(locale, "July"),
        8 => gettext(locale, "August"),
        9 => gettext(locale, "September"),
        10 => gettext(locale, "October"),
        11 => gettext(locale, "November"),
        _ => gettext(locale, "December"),
    }
    .into_owned()
}

pub fn month_heading(locale: Locale, month: Date) -> String {
    format!("{} {}", month_name(locale, month.month()), month.year())
}

pub fn weekday_headings(locale: Locale) -> [String; 7] {
    use jiff::civil::Weekday;
    [
        Weekday::Monday,
        Weekday::Tuesday,
        Weekday::Wednesday,
        Weekday::Thursday,
        Weekday::Friday,
        Weekday::Saturday,
        Weekday::Sunday,
    ]
    .map(|weekday| weekday_name(locale, weekday).chars().take(2).collect())
}

pub fn short_date(locale: Locale, date: Date) -> String {
    let month: String = month_name(locale, date.month()).chars().take(3).collect();
    format!("{} {month} {}", date.day(), date.year())
}

pub fn long_date(locale: Locale, date: Date) -> String {
    format!(
        "{}, {} {} {}",
        weekday_name(locale, date.weekday()),
        date.day(),
        month_name(locale, date.month()),
        date.year()
    )
}

pub fn now() -> i64 {
    #[cfg(test)]
    if let Some(clock) = fixed_clock::get() {
        return clock.now;
    }
    Timestamp::now().as_second()
}

#[cfg(test)]
pub mod fixed_clock {
    use std::cell::RefCell;

    #[derive(Clone)]
    pub struct Clock {
        pub now: i64,
        pub zone: jiff::tz::TimeZone,
        pub twelve_hour: bool,
    }

    thread_local! {
        static CLOCK: RefCell<Option<Clock>> = const { RefCell::new(None) };
    }

    pub(super) fn get() -> Option<Clock> {
        CLOCK.with(|clock| clock.borrow().clone())
    }

    #[must_use]
    pub struct Guard(Option<Clock>);

    impl Drop for Guard {
        fn drop(&mut self) {
            CLOCK.with(|clock| *clock.borrow_mut() = self.0.take());
        }
    }

    pub fn set(clock: Clock) -> Guard {
        Guard(CLOCK.with(|slot| slot.borrow_mut().replace(clock)))
    }
}

pub fn search_key(text: &str) -> String {
    use icu_normalizer::DecomposingNormalizerBorrowed;
    use icu_properties::{CodePointMapData, CodePointMapDataBorrowed, props::GeneralCategory};

    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    static MARKS: std::sync::OnceLock<CodePointMapDataBorrowed<'static, GeneralCategory>> =
        std::sync::OnceLock::new();
    let marks = MARKS.get_or_init(CodePointMapData::<GeneralCategory>::new);
    let decomposed = DecomposingNormalizerBorrowed::new_nfd().normalize(text);
    let mut stripped = String::with_capacity(decomposed.len());
    stripped.extend(
        decomposed
            .chars()
            .filter(|c| marks.get(*c) != GeneralCategory::NonspacingMark),
    );
    stripped
        .to_lowercase()
        .chars()
        .map(|c| if c == 'ς' { 'σ' } else { c })
        .collect()
}

pub fn search_matches(name: &str, needle: &str) -> bool {
    if name.contains(needle) {
        return true;
    }
    let mut parts = search_words(needle).peekable();
    if parts.peek().is_none() {
        return false;
    }
    let mut words = search_words(name);
    parts.all(|part| words.any(|word| word.starts_with(part)))
}

fn search_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || c.is_ascii_punctuation())
        .filter(|word| !word.is_empty())
}

pub fn duration(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub fn bytes(size: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut value = size as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{size} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn initials(name: &str) -> String {
    let mut words = name
        .split(|character: char| character.is_whitespace() || character == '-')
        .filter(|word| word.chars().any(char::is_alphanumeric));
    let first = words.next();
    let last = words.next_back();
    let mut initials = String::new();
    for word in [first, last].into_iter().flatten() {
        if let Some(character) = word.chars().find(|character| character.is_alphanumeric()) {
            initials.extend(character.to_uppercase());
        }
    }
    if initials.is_empty() {
        initials.push('#');
    }
    initials
}

pub fn call_length(locale: Locale, seconds: u64) -> String {
    use crate::i18n::gettext;
    let (hours, minutes, seconds) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    let text = match (hours, minutes, seconds) {
        (0, 0, _) => gettext(locale, "{seconds} s"),
        (0, _, 0) => gettext(locale, "{minutes} min"),
        (0, _, _) => gettext(locale, "{minutes} min {seconds} s"),
        (_, 0, _) => gettext(locale, "{hours} h"),
        _ => gettext(locale, "{hours} h {minutes} min"),
    };
    text.replace("{hours}", &hours.to_string())
        .replace("{minutes}", &minutes.to_string())
        .replace("{seconds}", &seconds.to_string())
}

pub fn call_duration(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn phone(digits: &str) -> String {
    let digits: String = digits.chars().filter(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return String::new();
    }
    if let Some(formatted) = brazilian_phone(&digits).or_else(|| french_phone(&digits)) {
        return formatted;
    }
    let (country, national) = digits.split_at(country_code_len(&digits).min(digits.len()));
    let mut out = format!("+{country}");
    let mut start = 0;
    while start < national.len() {
        let end = match national.len() - start {
            4 => national.len(),
            _ => (start + 3).min(national.len()),
        };
        out.push(' ');
        out.push_str(&national[start..end]);
        start = end;
    }
    out
}

fn country_code_len(digits: &str) -> usize {
    const TWO_DIGITS: [&str; 44] = [
        "20", "27", "30", "31", "32", "33", "34", "36", "39", "40", "41", "43", "44", "45", "46",
        "47", "48", "49", "51", "52", "53", "54", "55", "56", "57", "58", "60", "61", "62", "63",
        "64", "65", "66", "81", "82", "84", "86", "90", "91", "92", "93", "94", "95", "98",
    ];
    if digits.starts_with(['1', '7']) {
        1
    } else if TWO_DIGITS.iter().any(|code| digits.starts_with(code)) {
        2
    } else {
        3
    }
}

fn brazilian_phone(digits: &str) -> Option<String> {
    let national = digits.strip_prefix("55")?;
    let subscriber_len = match national.len() {
        10 | 11 => national.len() - 2,
        _ => return None,
    };
    let area = &national[..2];
    let subscriber = &national[2..2 + subscriber_len];
    let split = subscriber.len() - 4;
    Some(format!(
        "+55 ({area}) {}-{}",
        &subscriber[..split],
        &subscriber[split..]
    ))
}

fn french_phone(digits: &str) -> Option<String> {
    let (country, national) = ["33", "262", "590", "594", "596"]
        .into_iter()
        .find_map(|code| Some((code, digits.strip_prefix(code)?)))?;
    if national.len() != 9 {
        return None;
    }
    let lead = if country == "33" && !national.starts_with('8') {
        1
    } else {
        3
    };
    let mut out = format!("+{country} {}", &national[..lead]);
    for start in (lead..national.len()).step_by(2) {
        out.push(' ');
        out.push_str(&national[start..start + 2]);
    }
    Some(out)
}

pub fn hostname() -> String {
    gethostname::gethostname().to_string_lossy().into_owned()
}

pub fn hue(seed: &str) -> f32 {
    let mut hash: u32 = 2_166_136_261;
    for byte in seed.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    (hash % 360) as f32
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_sigma_matches_the_other() {
        let key = super::search_key;
        assert_eq!(key("ΟΣ"), key("Οσ"));
        assert_eq!(key("ΜΆΙΟΣ"), "μαιοσ");
        assert!(key("ΜΆΙΟΣ").contains(&key("Σ")));
    }

    #[test]
    fn a_call_length_reads_the_way_the_phone_shows_it() {
        assert_eq!(super::call_duration(0), "0:00");
        assert_eq!(super::call_duration(65), "1:05");
        assert_eq!(super::call_duration(3600 + 2 * 60 + 3), "1:02:03");
    }

    #[test]
    fn the_contact_editor_keeps_names_as_they_were_saved() {
        let names = |name, first| super::editor_names(name, first);
        let pair = |first: &str, last: &str| (first.to_owned(), last.to_owned());
        assert_eq!(
            names("first second", Some("first second")),
            pair("first second", "")
        );
        assert_eq!(
            names("first second third", Some("first second")),
            pair("first second", "third")
        );
        assert_eq!(names("My Dih", Some("My Dih")), pair("My Dih", ""));
        assert_eq!(names("Mary Ann", Some("Mar")), pair("Mary Ann", ""));
        assert_eq!(names(" Mary Ann Evans ", None), pair("Mary Ann Evans", ""));
        assert_eq!(names("Bob", Some("  ")), pair("Bob", ""));
        assert_eq!(names("山田太郎", None), pair("山田太郎", ""));
        assert_eq!(names("山田太郎", Some("太郎")), pair("山田太郎", ""));
        assert_eq!(names("محمد علي", Some("محمد")), pair("محمد", "علي"));
    }

    #[test]
    fn a_day_filter_covers_the_local_day_across_clock_changes() {
        use jiff::civil::date;
        use jiff::tz::TimeZone;
        let second = |text: &str| {
            text.parse::<jiff::Timestamp>()
                .expect("a timestamp")
                .as_second()
        };
        let berlin = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").expect("a zone");
        assert_eq!(
            super::day_bounds_in(date(2026, 9, 23), &berlin),
            Some((
                second("2026-09-22T22:00:00Z"),
                second("2026-09-23T22:00:00Z")
            )),
            "an ordinary day runs from local midnight to local midnight"
        );
        let (from, until) = super::day_bounds_in(date(2026, 3, 29), &berlin).expect("a range");
        assert_eq!(until - from, 23 * 3_600, "spring forward loses an hour");
        let (from, until) = super::day_bounds_in(date(2026, 10, 25), &berlin).expect("a range");
        assert_eq!(until - from, 25 * 3_600, "fall back gains one");
        let brasilia = TimeZone::posix("<-03>3<-02>,M11.1.0/0,M2.3.0/0").expect("a zone");
        assert_eq!(
            super::day_bounds_in(date(2018, 11, 4), &brasilia),
            Some((
                second("2018-11-04T03:00:00Z"),
                second("2018-11-05T02:00:00Z")
            ))
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn gnome_clock_formats_are_recognized() {
        use super::clock_preference::clock_format;
        assert_eq!(clock_format(Some("12h")), Some(true));
        assert_eq!(clock_format(Some("24h")), Some(false));
        assert_eq!(clock_format(Some("'12h'")), None);
        assert_eq!(clock_format(Some("")), None);
        assert_eq!(clock_format(None), None);
    }

    #[test]
    fn clock_patterns_from_every_platform_are_recognized() {
        for pattern in [
            "h:mm:ss tt",
            "h a",
            "K:mm a",
            "%r",
            "%I:%M:%S %p",
            "%l:%M %p",
        ] {
            assert!(super::pattern_is_twelve_hour(pattern), "{pattern}");
        }
        for pattern in ["HH:mm:ss", "H:mm", "%T", "%H:%M:%S", "HH 'h' mm", "HH"] {
            assert!(!super::pattern_is_twelve_hour(pattern), "{pattern}");
        }
    }

    #[test]
    fn time_of_day_switches_between_24_and_12_hour() {
        assert_eq!(time_of_day(0, 5, false), "00:05");
        assert_eq!(time_of_day(14, 5, false), "14:05");
        assert_eq!(time_of_day(0, 5, true), "12:05 AM");
        assert_eq!(time_of_day(9, 5, true), "9:05 AM");
        assert_eq!(time_of_day(12, 0, true), "12:00 PM");
        assert_eq!(time_of_day(14, 5, true), "2:05 PM");
        assert_eq!(time_of_day(23, 59, true), "11:59 PM");
    }

    #[test]
    fn image_paths_keep_the_native_path_after_loader_conversion() {
        for path in [
            r"C:\Users\Ada\photo.jpg",
            r"C:\Users\A B\100% #猫.png",
            r"\\server\share\photo.jpg",
            r"\\?\C:\cache\photo.jpg",
        ] {
            let uri = super::image_uri_for_platform(path, true);
            assert_eq!(uri.strip_prefix("file:///").unwrap(), path);
        }
        assert_eq!(
            super::image_uri_for_platform("/home/ada/猫 #1.png", false),
            "file:///home/ada/猫 #1.png"
        );
    }

    use super::*;

    #[test]
    fn initials_take_first_and_last_word() {
        assert_eq!(initials("Ada Lovelace"), "AL");
        assert_eq!(initials("ada"), "A");
        assert_eq!(initials("  "), "#");
        assert_eq!(initials("🎉 Party Planning"), "PP");
    }

    #[test]
    fn a_contact_search_matches_words_in_order() {
        let name = search_key("William Shakespeare");
        assert!(search_matches(&name, "will shak"));
        assert!(search_matches(&name, "w s"));
        assert!(search_matches(&name, "shake"));
        assert!(
            search_matches(&name, "liam"),
            "a plain substring still finds"
        );
        assert!(search_matches(&name, ""));
        assert!(
            !search_matches(&name, "-"),
            "a query with no words matches nothing"
        );
        assert!(
            !search_matches(&name, "shak will"),
            "words keep their order"
        );
        assert!(!search_matches(&name, "will x"));
        assert!(!search_matches(&name, "w w"), "one word cannot start two");
        let name = search_key("Ângela Ávila");
        assert!(search_matches(&name, "ang avi"), "accents are ignored");
        let name = search_key("John-Doe");
        assert!(search_matches(&name, "j d"), "a hyphen starts a new word");
        assert!(
            search_matches(&name, "-"),
            "punctuation alone still matches as a plain substring"
        );
        assert!(
            !search_matches(&search_key("Ada Lovelace"), "-"),
            "but never a name without it"
        );
        let name = search_key("~John Doe");
        assert!(
            search_matches(&name, "j d"),
            "a profile name's tilde is no word"
        );
        assert!(search_matches(&name, "jo"));
        let name = search_key("O'Brien");
        assert!(
            search_matches(&name, "o b"),
            "an apostrophe starts a new word"
        );
    }

    #[test]
    fn phone_numbers_are_grouped() {
        assert_eq!(phone("393331234567"), "+39 333 123 4567");
        assert_eq!(phone("15551234567"), "+1 555 123 4567");
        assert_eq!(phone("79161234567"), "+7 916 123 4567");
        assert_eq!(phone("584241234567"), "+58 424 123 4567");
        assert_eq!(phone("2348031234567"), "+234 803 123 4567");
        assert_eq!(phone("97150123456"), "+971 501 234 56");
        assert_eq!(phone("5511999999999"), "+55 (11) 99999-9999");
        assert_eq!(phone("551140028922"), "+55 (11) 4002-8922");
        assert_eq!(phone("551149508333"), "+55 (11) 4950-8333");
        assert_eq!(phone("+55 (11) 99999-9999"), "+55 (11) 99999-9999");
        assert_eq!(phone("33612345678"), "+33 6 12 34 56 78");
        assert_eq!(phone("33142685300"), "+33 1 42 68 53 00");
        assert_eq!(phone("33899123456"), "+33 899 12 34 56");
        assert_eq!(phone("+33 6 12 34 56 78"), "+33 6 12 34 56 78");
        assert_eq!(phone("262692123456"), "+262 692 12 34 56");
        assert_eq!(phone("590690123456"), "+590 690 12 34 56");
        assert_eq!(phone("594694123456"), "+594 694 12 34 56");
        assert_eq!(phone("596696123456"), "+596 696 12 34 56");
        assert_eq!(phone("3361234567"), "+33 612 345 67");
        assert_eq!(phone(""), "");
    }

    #[test]
    fn stamps_fall_back_to_dates() {
        let when = Timestamp::from_second(1_700_000_000)
            .expect("valid")
            .to_zoned(jiff::tz::TimeZone::UTC);
        let date = when.date();
        assert_eq!(
            stamp_relative_to(Locale::English, date, date, &when),
            time_of_day(22, 13, twelve_hour_clock())
        );
        assert_eq!(
            stamp_relative_to(Locale::English, date, date.tomorrow().expect("date"), &when),
            "Yesterday"
        );
        assert_eq!(
            stamp_relative_to(
                Locale::English,
                date,
                date.checked_add(jiff::Span::new().days(3)).expect("date"),
                &when
            ),
            "Tuesday"
        );
        assert_eq!(
            stamp_relative_to(
                Locale::English,
                date,
                date.checked_add(jiff::Span::new().days(30)).expect("date"),
                &when
            ),
            "14 Nov 2023"
        );
    }

    #[test]
    fn sizes_and_durations_read_naturally() {
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(2_048), "2.0 KB");
        assert_eq!(bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(duration(75), "1:15");
    }

    #[test]
    fn disappearing_timers_read_as_whatsapp_words_them() {
        let line = |seconds| {
            crate::util::disappearing_line(Locale::English, seconds)
                .unwrap_or_default()
                .replace("Disappearing messages: ", "")
        };
        assert_eq!(line(Some(0)), "Off");
        assert_eq!(line(Some(86_400)), "24 hours");
        assert_eq!(line(Some(604_800)), "7 days");
        assert_eq!(line(Some(7_776_000)), "90 days");
        assert_eq!(line(Some(3_600)), "3600s");
        assert_eq!(
            crate::util::disappearing_line(Locale::English, None),
            None,
            "an unknown timer says nothing"
        );
    }

    #[test]
    fn a_timer_change_notice_names_who_and_to_what() {
        let notice = crate::util::disappearing_change;
        assert_eq!(
            notice(Locale::English, "You", 604_800),
            "You changed the disappearing messages setting to 7 days"
        );
        assert_eq!(
            notice(Locale::English, "Ada", 7_776_000),
            "Ada changed the disappearing messages setting to 90 days"
        );
        assert_eq!(
            notice(Locale::English, "You", 0),
            "You turned off disappearing messages"
        );
    }
}

#[cfg(test)]
mod international_phone_tests {
    #[test]
    fn supported_formatting_never_swallows_extra_recipient_digits() {
        for input in ["+1 (555) 123-4567", "15551234567", "  +55 11 99999-9999  "] {
            assert!(super::international_phone(input).is_some(), "{input}");
        }
        for input in [
            "+1 (555) 123-4567 ext. 89",
            "05512345678",
            "1234567890123456",
            "123456",
            "++15551234567",
            "1+5551234567",
            "+1 (555 1234567",
            "١٥٥٥١٢٣٤٥٦٧",
        ] {
            assert!(super::international_phone(input).is_none(), "{input}");
        }
    }
}
