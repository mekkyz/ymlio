//! Tells a clear time from a text that git may have read in another way than it was meant.

/// A text that is no clear time.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct UnclearTime {
    /// What git made of it, on the clock of this computer, such as `2026-12-03 17:39`.
    pub read_as: String,
    /// When the commit was made, if the text is the name of one.
    pub committed: Option<String>,
}

const DAYS: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];
const UNITS: [&str; 7] = ["second", "minute", "hour", "day", "week", "month", "year"];

/// True for `2026-08-01`, also with a time, `yesterday`, `2 weeks ago`, `last friday` and seconds since 1970.
pub(super) fn is_clear(text: &str) -> bool {
    let text = text.trim().to_ascii_lowercase();
    let seconds = text.strip_prefix('@').unwrap_or(&text);
    if seconds.len() >= 9 && seconds.bytes().all(|byte| byte.is_ascii_digit()) {
        return true;
    }
    let (day, time) = text.split_at_checked(10).unwrap_or((&text, ""));
    if is_date(day) {
        return time.is_empty() || time.strip_prefix([' ', 't']).is_some_and(is_time_of_day);
    }
    let words: Vec<&str> = text.split([' ', '.']).filter(|word| !word.is_empty()).collect();
    match words.as_slice() {
        ["now" | "today" | "yesterday"] => true,
        ["last", word] => is_unit(word) || word.len() >= 3 && DAYS.iter().any(|day| day.starts_with(word)),
        [amounts @ .., "ago"] | amounts => {
            let is_amount = |pair: &[&str]| matches!(pair, [count, unit] if is_count(count) && is_unit(unit));
            !amounts.is_empty() && amounts.chunks(2).all(is_amount)
        }
    }
}

fn is_count(word: &str) -> bool {
    word.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_unit(word: &str) -> bool {
    UNITS.contains(&word.strip_suffix('s').unwrap_or(word))
}

fn is_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split(['-', '/']).collect();
    let [year, month, day] = parts.as_slice() else {
        return false;
    };
    let is_within =
        |part: &str, most: u32| part.len() == 2 && part.parse().is_ok_and(|part| (1..=most).contains(&part));
    let last_day = match *month {
        "02" => 29,
        "04" | "06" | "09" | "11" => 30,
        _ => 31,
    };
    year.len() == 4 && is_count(year) && is_within(month, 12) && is_within(day, last_day)
}

/// `10:00`, also with seconds and a time zone.
fn is_time_of_day(text: &str) -> bool {
    let (hour, rest) = text.split_once(':').unwrap_or_default();
    let minute = rest.get(..2).unwrap_or_default();
    let is_below = |part: &str, end: u32| part.len() == 2 && part.parse().is_ok_and(|part: u32| part < end);
    let known = |character: char| character.is_ascii_digit() || matches!(character, ':' | '+' | '-' | '.' | 'z' | ' ');
    is_below(hour, 24) && is_below(minute, 60) && rest.chars().all(known)
}

/// The day and the time of seconds since 1970, such as `2026-08-01 10:00:00`.
pub(super) fn written(time: i64) -> String {
    const DAYS_IN_400_YEARS: i64 = 146_097;
    let (days, seconds) = (time.div_euclid(86_400), time.rem_euclid(86_400));
    // years that start in March have the leap day at their end
    let since_march = days + 719_468;
    let (era, day) = (
        since_march.div_euclid(DAYS_IN_400_YEARS),
        since_march.rem_euclid(DAYS_IN_400_YEARS),
    );
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 { (month + 3, 0) } else { (month - 9, 1) };
    let year = year + era * 400 + next;
    let (hour, minute, second) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clear_time_needs_no_note() {
        for text in [
            "2026-08-01",
            "2026/08/01",
            "2026-08-01 10:00",
            "2026-08-01T10:00:00+02:00",
            "2026-08-01T08:00:00Z",
            "@1764547200",
            "1764547200",
            "yesterday",
            " Today ",
            "now",
            "2 weeks ago",
            "2.weeks.ago",
            "1 day 3 hours ago",
            "3 months",
            "last week",
            "last Fri",
        ] {
            assert!(is_clear(text), "{text}");
        }
        for text in [
            "3 monhts ago",
            "2026-13-45",
            "2026-02-30",
            "2026-04-31",
            "2026-08-01 25:00",
            "2026-08-01 x",
            "01/12/2026",
            "1.12.2026",
            "2026",
            "5",
            "ago",
            "a week ago",
            "v0.1",
            "last fr",
            "last v2",
            "noon",
            "10am yesterday",
            "ä2",
        ] {
            assert!(!is_clear(text), "{text}");
        }
    }

    #[test]
    fn seconds_are_written_as_a_date() {
        for (time, expected) in [
            (0, "1970-01-01 00:00:00"),
            (-1, "1969-12-31 23:59:59"),
            (951_782_400, "2000-02-29 00:00:00"),
            (1_772_323_199, "2026-02-28 23:59:59"),
            (1_796_319_583, "2026-12-03 17:39:43"),
            (4_107_542_400, "2100-03-01 00:00:00"),
        ] {
            assert_eq!(written(time), expected);
        }
    }
}
