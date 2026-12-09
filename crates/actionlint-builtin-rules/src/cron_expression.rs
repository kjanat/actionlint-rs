#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CronField {
    Minute,
    Hour,
    DayOfMonth,
    Month,
    DayOfWeek,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CronFieldProblem {
    EmptyField,
    RangeNeedsStartAndEnd,
    StepNeedsStartAndSize,
    StepSizeIsNotAWholeNumberInRange { size: String },
    ValueIsNotANumberOrName { value: String },
    ValueOutOfRange { value: u64 },
    RangeStartsAfterEnd { start: u32, end: u32 },
    WildcardAsRangeBound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CronExpressionProblem {
    WrongFieldCount {
        found: usize,
    },
    InvalidField {
        field: CronField,
        text: String,
        problem: CronFieldProblem,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CronFieldValues(u64);

impl CronFieldValues {
    fn single(value: u32) -> Self {
        Self(1_u64 << value)
    }

    fn stepped(start: u32, end: u32, step: u32) -> Self {
        let mut bits = 0_u64;
        let mut value = start;
        while value <= end {
            bits |= 1_u64 << value;
            value += step;
        }
        Self(bits)
    }

    fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub fn contains(self, value: u32) -> bool {
        value < 64 && self.0 & (1_u64 << value) != 0
    }

    pub fn values(self) -> impl Iterator<Item = u32> {
        (0..64).filter(move |value| self.contains(*value))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CronSchedule {
    pub minutes: CronFieldValues,
    pub hours: CronFieldValues,
    pub days_of_month: CronFieldValues,
    pub days_of_week: CronFieldValues,
}

struct FieldDomain {
    minimum: u32,
    maximum: u32,
    names: &'static [(&'static str, u32)],
}

/// The field ranges and names follow `cron-constants.ts` in the language services.
///
/// - names: [`cron-constants.ts`, lines 3 to 26][cron-names]
/// - field ranges: [`cron-constants.ts`, lines 28 to 32][cron-ranges]
///
/// [cron-names]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/cron-constants.ts#L3-L26
/// [cron-ranges]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/cron-constants.ts#L28-L32
const MINUTE_DOMAIN: FieldDomain = FieldDomain {
    minimum: 0,
    maximum: 59,
    names: &[],
};
const HOUR_DOMAIN: FieldDomain = FieldDomain {
    minimum: 0,
    maximum: 23,
    names: &[],
};
const DAY_OF_MONTH_DOMAIN: FieldDomain = FieldDomain {
    minimum: 1,
    maximum: 31,
    names: &[],
};
const MONTH_DOMAIN: FieldDomain = FieldDomain {
    minimum: 1,
    maximum: 12,
    names: &[
        ("jan", 1),
        ("feb", 2),
        ("mar", 3),
        ("apr", 4),
        ("may", 5),
        ("jun", 6),
        ("jul", 7),
        ("aug", 8),
        ("sep", 9),
        ("oct", 10),
        ("nov", 11),
        ("dec", 12),
    ],
};
const DAY_OF_WEEK_DOMAIN: FieldDomain = FieldDomain {
    minimum: 0,
    maximum: 6,
    names: &[
        ("sun", 0),
        ("mon", 1),
        ("tue", 2),
        ("wed", 3),
        ("thu", 4),
        ("fri", 5),
        ("sat", 6),
    ],
};

impl CronField {
    const ALL: [Self; 5] = [
        Self::Minute,
        Self::Hour,
        Self::DayOfMonth,
        Self::Month,
        Self::DayOfWeek,
    ];

    fn domain(self) -> &'static FieldDomain {
        match self {
            Self::Minute => &MINUTE_DOMAIN,
            Self::Hour => &HOUR_DOMAIN,
            Self::DayOfMonth => &DAY_OF_MONTH_DOMAIN,
            Self::Month => &MONTH_DOMAIN,
            Self::DayOfWeek => &DAY_OF_WEEK_DOMAIN,
        }
    }

    pub fn minimum(self) -> u32 {
        self.domain().minimum
    }

    pub fn maximum(self) -> u32 {
        self.domain().maximum
    }

    pub fn has_names(self) -> bool {
        !self.domain().names.is_empty()
    }
}

/// The grammar and operator precedence follow `isValidCron` and `validateCronPart` in the
/// language services.
///
/// - `isValidCron`: [`cron.ts`, line 83][is-valid-cron]
/// - `validateCronPart`: [`cron.ts`, line 124][validate-cron-part]
///
/// [is-valid-cron]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/cron.ts#L83
/// [validate-cron-part]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/cron.ts#L124
pub fn parse_cron_expression(text: &str) -> Result<CronSchedule, CronExpressionProblem> {
    let fields = split_fields(text);
    let [minute, hour, day_of_month, month, day_of_week] = fields.as_slice() else {
        return Err(CronExpressionProblem::WrongFieldCount {
            found: fields.len(),
        });
    };
    let mut values = [CronFieldValues(0); 5];
    for ((field, field_text), slot) in CronField::ALL
        .into_iter()
        .zip([minute, hour, day_of_month, month, day_of_week])
        .zip(values.iter_mut())
    {
        *slot = parse_field(field, field_text).map_err(|problem| {
            CronExpressionProblem::InvalidField {
                field,
                text: (*field_text).to_owned(),
                problem,
            }
        })?;
    }
    let [minutes, hours, days_of_month, _, days_of_week] = values;
    Ok(CronSchedule {
        minutes,
        hours,
        days_of_month,
        days_of_week,
    })
}

fn split_fields(text: &str) -> Vec<&str> {
    let parts: Vec<&str> = text.split(' ').collect();
    let last = parts.len().saturating_sub(1);
    parts
        .iter()
        .enumerate()
        .filter(|(index, part)| !part.is_empty() || *index == 0 || *index == last)
        .map(|(_, part)| *part)
        .collect()
}

fn parse_field(field: CronField, text: &str) -> Result<CronFieldValues, CronFieldProblem> {
    let domain = field.domain();
    if let Some(value) = named_value(domain, text) {
        return Ok(CronFieldValues::single(value));
    }
    if text == "*" {
        return Ok(CronFieldValues::stepped(domain.minimum, domain.maximum, 1));
    }
    if text.is_empty() {
        return Err(CronFieldProblem::EmptyField);
    }
    if text.contains(',') {
        if text.split(',').all(str::is_empty) {
            return Err(CronFieldProblem::EmptyField);
        }
        return text
            .split(',')
            .filter(|item| !item.is_empty())
            .try_fold(CronFieldValues(0), |values, item| {
                Ok(values.union(parse_field(field, item)?))
            });
    }
    if text.contains('/') {
        let [start, size] = text.split('/').collect::<Vec<_>>()[..] else {
            return Err(CronFieldProblem::StepNeedsStartAndSize);
        };
        if start.is_empty() || size.is_empty() {
            return Err(CronFieldProblem::StepNeedsStartAndSize);
        }
        let step = whole_number(size)
            .filter(|step| {
                (u64::from(domain.minimum.max(1))..=u64::from(domain.maximum)).contains(step)
            })
            .and_then(|step| u32::try_from(step).ok())
            .ok_or_else(|| CronFieldProblem::StepSizeIsNotAWholeNumberInRange {
                size: size.to_owned(),
            })?;
        let (first, last) = match start {
            "*" => (domain.minimum, domain.maximum),
            _ if start.contains('-') => range_bounds(domain, start)?,
            _ => (single_value(domain, start)?, domain.maximum),
        };
        return Ok(CronFieldValues::stepped(first, last, step));
    }
    if text.contains('-') {
        let (first, last) = range_bounds(domain, text)?;
        return Ok(CronFieldValues::stepped(first, last, 1));
    }
    single_value(domain, text).map(CronFieldValues::single)
}

fn range_bounds(domain: &FieldDomain, text: &str) -> Result<(u32, u32), CronFieldProblem> {
    let [start, end] = text.split('-').collect::<Vec<_>>()[..] else {
        return Err(CronFieldProblem::RangeNeedsStartAndEnd);
    };
    if start.is_empty() || end.is_empty() {
        return Err(CronFieldProblem::RangeNeedsStartAndEnd);
    }
    if start == "*" || end == "*" {
        return Err(CronFieldProblem::WildcardAsRangeBound);
    }
    let first = single_value(domain, start)?;
    let last = single_value(domain, end)?;
    if first > last {
        return Err(CronFieldProblem::RangeStartsAfterEnd {
            start: first,
            end: last,
        });
    }
    Ok((first, last))
}

fn single_value(domain: &FieldDomain, text: &str) -> Result<u32, CronFieldProblem> {
    if let Some(value) = named_value(domain, text) {
        return Ok(value);
    }
    let value = whole_number(text).ok_or_else(|| CronFieldProblem::ValueIsNotANumberOrName {
        value: text.to_owned(),
    })?;
    u32::try_from(value)
        .ok()
        .filter(|value| (domain.minimum..=domain.maximum).contains(value))
        .ok_or(CronFieldProblem::ValueOutOfRange { value })
}

fn named_value(domain: &FieldDomain, text: &str) -> Option<u32> {
    domain
        .names
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(text))
        .map(|(_, value)| *value)
}

fn whole_number(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let significant = text.trim_start_matches('0');
    if significant.len() > 19 {
        return Some(u64::MAX);
    }
    Some(significant.parse().unwrap_or(0))
}

const MINUTES_PER_DAY: u32 = 24 * 60;

impl CronSchedule {
    pub fn shortest_interval_in_minutes(&self) -> Option<u32> {
        let firing_minutes: Vec<u32> = self
            .hours
            .values()
            .flat_map(|hour| self.minutes.values().map(move |minute| hour * 60 + minute))
            .collect();
        let within_day = firing_minutes
            .windows(2)
            .filter_map(|pair| match pair {
                [earlier, later] => Some(later - earlier),
                _ => None,
            })
            .min();
        let across_midnight = match (firing_minutes.first(), firing_minutes.last()) {
            (Some(first), Some(last)) if self.consecutive_days_can_both_run() => {
                Some(first + MINUTES_PER_DAY - last)
            }
            _ => None,
        };
        within_day.into_iter().chain(across_midnight).min()
    }

    fn consecutive_days_can_both_run(&self) -> bool {
        let every_day_of_month = (1..=31).all(|day| self.days_of_month.contains(day));
        let every_day_of_week = (0..=6).all(|day| self.days_of_week.contains(day));
        let consecutive_weekdays = (0..=6).any(|day| {
            self.days_of_week.contains(day) && self.days_of_week.contains((day + 1) % 7)
        });
        let consecutive_days_of_month = (1..=30)
            .any(|day| self.days_of_month.contains(day) && self.days_of_month.contains(day + 1))
            || (self.days_of_month.contains(1)
                && (28..=31).any(|day| self.days_of_month.contains(day)));
        match (every_day_of_month, every_day_of_week) {
            (true, true) => true,
            (true, false) => consecutive_weekdays,
            (false, true) => consecutive_days_of_month,
            (false, false) => true,
        }
    }
}
