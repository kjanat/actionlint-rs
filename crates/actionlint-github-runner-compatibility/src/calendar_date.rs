use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CalendarDate {
    days_since_unix_epoch: i64,
}

impl CalendarDate {
    pub fn parse(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        let is_digits = |range: std::ops::Range<usize>| {
            bytes
                .get(range)
                .is_some_and(|digits| digits.iter().all(u8::is_ascii_digit))
        };
        if bytes.len() != 10
            || bytes.get(4) != Some(&b'-')
            || bytes.get(7) != Some(&b'-')
            || !is_digits(0..4)
            || !is_digits(5..7)
            || !is_digits(8..10)
        {
            return None;
        }
        let year: i64 = text.get(0..4)?.parse().ok()?;
        let month: i64 = text.get(5..7)?.parse().ok()?;
        let day: i64 = text.get(8..10)?.parse().ok()?;
        if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
            return None;
        }
        Some(Self {
            days_since_unix_epoch: days_from_civil(year, month, day),
        })
    }

    pub fn from_days_since_unix_epoch(days_since_unix_epoch: i64) -> Self {
        Self {
            days_since_unix_epoch,
        }
    }

    pub fn days_before(self, days: u32) -> Self {
        Self {
            days_since_unix_epoch: self.days_since_unix_epoch - i64::from(days),
        }
    }
}

impl fmt::Display for CalendarDate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day) = civil_from_days(self.days_since_unix_epoch);
        write!(formatter, "{year:04}-{month:02}-{day:02}")
    }
}

fn is_leap_year(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The conversions follow `days_from_civil` and `civil_from_days` of Howard Hinnant's date
/// algorithms.
///
/// - [`chrono-Compatible Low-Level Date Algorithms`][date-algorithms]
///
/// [date-algorithms]: https://howardhinnant.github.io/date_algorithms.html
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let shifted_month = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::CalendarDate;

    #[test]
    fn a_date_reads_and_prints_as_year_month_day() {
        let dates: Vec<Option<String>> = [
            "2026-12-08",
            "2024-02-29",
            "1970-01-01",
            "0001-03-01",
            "2025-02-29",
            "2026-13-01",
            "2026-1-01",
            "2026-01-01T00",
            "+026-01-01",
        ]
        .into_iter()
        .map(|text| CalendarDate::parse(text).map(|date| date.to_string()))
        .collect();
        similar_asserts::assert_eq!(
            actual: dates,
            expected: [
                Some("2026-12-08".to_owned()),
                Some("2024-02-29".to_owned()),
                Some("1970-01-01".to_owned()),
                Some("0001-03-01".to_owned()),
                None,
                None,
                None,
                None,
                None,
            ]
        );
    }

    #[test]
    fn days_count_from_the_unix_epoch_across_months_and_leap_years() {
        similar_asserts::assert_eq!(
            actual: (
                CalendarDate::from_days_since_unix_epoch(0).to_string(),
                CalendarDate::from_days_since_unix_epoch(20_431).to_string(),
                CalendarDate::parse("2026-09-23").map(|date| date.days_before(90).to_string()),
                CalendarDate::parse("2024-03-01").map(|date| date.days_before(1).to_string()),
            ),
            expected: (
                "1970-01-01".to_owned(),
                "2025-12-09".to_owned(),
                Some("2026-06-25".to_owned()),
                Some("2024-02-29".to_owned()),
            )
        );
    }
}
