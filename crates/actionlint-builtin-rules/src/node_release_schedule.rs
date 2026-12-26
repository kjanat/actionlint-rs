use actionlint_project_model::runner_inventory_and_support_lifecycle::CalendarDate;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleEvent;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleEventKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleEventTiming;
use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleSubject;
use actionlint_project_model::runner_inventory_and_support_lifecycle::ServiceKind;

/// The Node.js release schedule that the Go implementation embeds.
///
/// - [`node-source.txt`][node-source]
///
/// [node-source]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/lifecycle/data/node-source.txt
pub const NODE_RELEASE_SCHEDULE_URL: &str = "https://raw.githubusercontent.com/nodejs/Release/6065a837c0c151577f449c666fec019069ffba77/schedule.json";

/// The release dates of each Node.js major, from the Node.js release schedule that the Go
/// implementation embeds.
///
/// - The schedule: [`schedule.json`][schedule]
/// - The embedded copy: [`node-schedule.json`][go-copy]
///
/// [schedule]: https://raw.githubusercontent.com/nodejs/Release/6065a837c0c151577f449c666fec019069ffba77/schedule.json
/// [go-copy]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/lifecycle/data/node-schedule.json
const NODE_RELEASES: &[(u32, &str, &str)] = &[
    (4, "2015-09-08", "2018-04-30"),
    (5, "2015-10-29", "2016-06-30"),
    (6, "2016-04-26", "2019-04-30"),
    (7, "2016-10-25", "2017-06-30"),
    (8, "2017-05-30", "2019-12-31"),
    (9, "2017-10-01", "2018-06-30"),
    (10, "2018-04-24", "2021-04-30"),
    (11, "2018-10-23", "2019-06-01"),
    (12, "2019-04-23", "2022-04-30"),
    (13, "2019-10-22", "2020-06-01"),
    (14, "2020-04-21", "2023-04-30"),
    (15, "2020-10-20", "2021-06-01"),
    (16, "2021-04-20", "2023-09-11"),
    (17, "2021-10-19", "2022-06-01"),
    (18, "2022-04-19", "2025-04-30"),
    (19, "2022-10-18", "2023-06-01"),
    (20, "2023-04-18", "2026-04-30"),
    (21, "2023-10-17", "2024-06-01"),
    (22, "2024-04-24", "2027-04-30"),
    (23, "2024-10-16", "2025-06-01"),
    (24, "2025-05-06", "2028-04-30"),
    (25, "2025-10-15", "2026-06-01"),
    (26, "2026-05-05", "2029-04-30"),
    (27, "2027-04-22", "2030-04-30"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeRelease {
    pub major: u32,
    pub start: CalendarDate,
    pub end: CalendarDate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeReleasePhase {
    NotYetReleased,
    Supported,
    SupportEnded,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeLifecycle {
    pub release: NodeRelease,
    pub phase: NodeReleasePhase,
    pub event: LifecycleEvent,
}

/// A selector names one major when it is `16`, `v16`, `16.x`, `16.20` or `16.20.2`, as the
/// selector pattern of `NodeLifecycle` in the Go implementation reads it.
///
/// - [`node.go`, lines 39 to 68][node-lifecycle]
///
/// [node-lifecycle]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/lifecycle/node.go#L39-L68
pub fn node_major_of_selector(selector: &str) -> Option<u32> {
    let selector = selector.strip_prefix('v').unwrap_or(selector);
    let mut parts = selector.split('.');
    let major = parts.next()?;
    let is_number = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && (part == "0" || !part.starts_with('0'))
    };
    let is_wildcard = |part: &str| matches!(part, "x" | "X" | "*");
    if !is_number(major) || major == "0" {
        return None;
    }
    match (parts.next(), parts.next(), parts.next()) {
        (None, None, None) => {}
        (Some(minor), None, None) if is_wildcard(minor) || is_number(minor) => {}
        (Some(minor), Some(patch), None)
            if is_number(minor) && (is_wildcard(patch) || is_number(patch)) => {}
        (Some(_), _, _) | (None, Some(_), _) | (None, None, Some(_)) => return None,
    }
    major.parse().ok()
}

pub fn node_lifecycle(
    selector: &str,
    as_of: CalendarDate,
    service: Option<ServiceKind>,
) -> Option<NodeLifecycle> {
    let major = node_major_of_selector(selector)?;
    let (_, start, end) = NODE_RELEASES
        .iter()
        .find(|(release_major, _, _)| *release_major == major)?;
    let release = NodeRelease {
        major,
        start: CalendarDate::parse(start)?,
        end: CalendarDate::parse(end)?,
    };
    let (phase, kind, effective, timing) = if as_of < release.start {
        (
            NodeReleasePhase::NotYetReleased,
            LifecycleEventKind::SupportStarts,
            release.start,
            LifecycleEventTiming::InEffect,
        )
    } else if as_of >= release.end {
        (
            NodeReleasePhase::SupportEnded,
            LifecycleEventKind::SupportEnds,
            release.end,
            LifecycleEventTiming::InEffect,
        )
    } else {
        (
            NodeReleasePhase::Supported,
            LifecycleEventKind::SupportEnds,
            release.end,
            LifecycleEventTiming::Upcoming,
        )
    };
    Some(NodeLifecycle {
        release,
        phase,
        event: LifecycleEvent {
            subject: LifecycleSubject::LanguageRuntimes,
            name: format!("node{major}"),
            source: NODE_RELEASE_SCHEDULE_URL.to_owned(),
            kind,
            service,
            effective: Some(effective),
            announced: None,
            as_of,
            timing,
        },
    })
}

#[cfg(test)]
mod tests {
    use actionlint_project_model::runner_inventory_and_support_lifecycle::CalendarDate;
    use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleEventKind;
    use actionlint_project_model::runner_inventory_and_support_lifecycle::LifecycleEventTiming;

    use super::NodeReleasePhase;
    use super::node_lifecycle;
    use super::node_major_of_selector;

    #[test]
    fn a_selector_names_one_major_or_none() {
        let majors: Vec<(&str, Option<u32>)> = [
            "16",
            "v16",
            "16.x",
            "16.X",
            "16.*",
            "16.20",
            "16.20.x",
            "16.20.2",
            "0",
            "016",
            "16.x.1",
            "lts/*",
            "",
            ">=16",
            "16.20.2.1",
        ]
        .into_iter()
        .map(|selector| (selector, node_major_of_selector(selector)))
        .collect();
        similar_asserts::assert_eq!(
            actual: majors,
            expected: [
                ("16", Some(16)),
                ("v16", Some(16)),
                ("16.x", Some(16)),
                ("16.X", Some(16)),
                ("16.*", Some(16)),
                ("16.20", Some(16)),
                ("16.20.x", Some(16)),
                ("16.20.2", Some(16)),
                ("0", None),
                ("016", None),
                ("16.x.1", None),
                ("lts/*", None),
                ("", None),
                (">=16", None),
                ("16.20.2.1", None),
            ]
        );
    }

    /// The majors and the date follow the Go fixtures of `runtime-lifecycle`, which the Go
    /// comparison assesses on 2026-12-08.
    #[test]
    fn a_major_is_unreleased_supported_or_past_its_end_on_the_assessment_date() {
        let as_of = CalendarDate::parse("2026-12-08").unwrap();
        let phases: Vec<_> = ["16", "24", "27", "3"]
            .into_iter()
            .map(|selector| {
                node_lifecycle(selector, as_of, None).map(|lifecycle| {
                    (
                        lifecycle.phase,
                        lifecycle.event.kind,
                        lifecycle.event.timing,
                        lifecycle.event.effective.map(|date| date.to_string()),
                    )
                })
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: phases,
            expected: [
                Some((
                    NodeReleasePhase::SupportEnded,
                    LifecycleEventKind::SupportEnds,
                    LifecycleEventTiming::InEffect,
                    Some("2023-09-11".to_owned())
                )),
                Some((
                    NodeReleasePhase::Supported,
                    LifecycleEventKind::SupportEnds,
                    LifecycleEventTiming::Upcoming,
                    Some("2028-04-30".to_owned())
                )),
                Some((
                    NodeReleasePhase::NotYetReleased,
                    LifecycleEventKind::SupportStarts,
                    LifecycleEventTiming::InEffect,
                    Some("2027-04-22".to_owned())
                )),
                None,
            ]
        );
    }
}
