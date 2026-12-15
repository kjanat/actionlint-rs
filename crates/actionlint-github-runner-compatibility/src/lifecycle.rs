use crate::calendar_date::CalendarDate;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LifecycleSubject {
    Runners,
    ActionRuntimes,
    LanguageRuntimes,
}

pub const LIFECYCLE_SUBJECT_NAMES: &[&str] = &["runners", "action-runtimes", "language-runtimes"];

impl LifecycleSubject {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "runners" => Some(Self::Runners),
            "action-runtimes" => Some(Self::ActionRuntimes),
            "language-runtimes" => Some(Self::LanguageRuntimes),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LifecycleEventKind {
    SupportEnds,
    SupportStarts,
    RuntimeReplaced,
}

pub const LIFECYCLE_EVENT_KIND_NAMES: &[&str] =
    &["support-ends", "support-starts", "runtime-replaced"];

impl LifecycleEventKind {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "support-ends" => Some(Self::SupportEnds),
            "support-starts" => Some(Self::SupportStarts),
            "runtime-replaced" => Some(Self::RuntimeReplaced),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::SupportEnds => "support-ends",
            Self::SupportStarts => "support-starts",
            Self::RuntimeReplaced => "runtime-replaced",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ServiceKind {
    GitHubCom,
    GitHubDataResidency,
    GitHubEnterpriseServer,
}

pub const SERVICE_KIND_NAMES: &[&str] = &["github.com", "github-data-residency", "ghes"];

impl ServiceKind {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "github.com" => Some(Self::GitHubCom),
            "github-data-residency" => Some(Self::GitHubDataResidency),
            "ghes" => Some(Self::GitHubEnterpriseServer),
            _ => None,
        }
    }
}

/// The services follow `ParseService` of the Go implementation: only GitHub Enterprise Server
/// carries a version.
///
/// - [`service.go`, lines 26 to 44][parse-service]
///
/// [parse-service]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/services/service.go#L26-L44
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum WorkflowService {
    #[default]
    Unknown,
    GitHubCom,
    GitHubDataResidency,
    GitHubEnterpriseServer {
        version: Option<ServerVersion>,
    },
}

impl WorkflowService {
    pub fn kind(&self) -> Option<ServiceKind> {
        match self {
            Self::Unknown => None,
            Self::GitHubCom => Some(ServiceKind::GitHubCom),
            Self::GitHubDataResidency => Some(ServiceKind::GitHubDataResidency),
            Self::GitHubEnterpriseServer { .. } => Some(ServiceKind::GitHubEnterpriseServer),
        }
    }

    pub fn version(&self) -> Option<&ServerVersion> {
        match self {
            Self::GitHubEnterpriseServer { version } => version.as_ref(),
            Self::Unknown | Self::GitHubCom | Self::GitHubDataResidency => None,
        }
    }

    pub fn parse(kind: &str, version: &str) -> Result<Self, WorkflowServiceProblem> {
        let service = match kind {
            "" | "unknown" => Self::Unknown,
            "github.com" => Self::GitHubCom,
            "github-data-residency" => Self::GitHubDataResidency,
            "ghes" => {
                return if version.is_empty() {
                    Ok(Self::GitHubEnterpriseServer { version: None })
                } else {
                    ServerVersion::parse(version)
                        .map(|version| Self::GitHubEnterpriseServer {
                            version: Some(version),
                        })
                        .ok_or_else(|| WorkflowServiceProblem::InvalidVersion(version.to_owned()))
                };
            }
            other => return Err(WorkflowServiceProblem::UnknownKind(other.to_owned())),
        };
        if version.is_empty() {
            Ok(service)
        } else {
            Err(WorkflowServiceProblem::VersionWithoutEnterpriseServer {
                kind: kind.to_owned(),
            })
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum WorkflowServiceProblem {
    UnknownKind(String),
    VersionWithoutEnterpriseServer { kind: String },
    InvalidVersion(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ServerVersion(Vec<u64>);

impl ServerVersion {
    pub fn parse(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.split('.').collect();
        if !(2..=3).contains(&parts.len()) {
            return None;
        }
        parts
            .iter()
            .map(|part| {
                (!part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
                    .then(|| part.parse::<u64>().ok())
                    .flatten()
            })
            .collect::<Option<Vec<u64>>>()
            .map(Self)
    }

    pub fn compare(&self, other: &Self) -> std::cmp::Ordering {
        let length = self.0.len().max(other.0.len());
        (0..length)
            .map(|index| {
                let left = self.0.get(index).copied().unwrap_or(0);
                let right = other.0.get(index).copied().unwrap_or(0);
                left.cmp(&right)
            })
            .find(|ordering| ordering.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NotificationStart {
    DaysBeforeTheEffectiveDate(u32),
    OnTheEffectiveDate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum NotificationSeverity {
    Information,
    Warning,
    Error,
}

pub const NOTIFICATION_SEVERITY_NAMES: &[&str] = &["info", "warning", "error"];

impl NotificationSeverity {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "info" => Some(Self::Information),
            "warning" => Some(Self::Warning),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LifecycleNotification {
    pub start: NotificationStart,
    pub severity: NotificationSeverity,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LifecyclePolicy {
    pub id: String,
    pub description: String,
    pub subjects: Vec<LifecycleSubject>,
    pub events: Vec<LifecycleEventKind>,
    pub services: Vec<ServiceKind>,
    pub notifications: Vec<LifecycleNotification>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LifecycleEvent {
    pub subject: LifecycleSubject,
    pub kind: LifecycleEventKind,
    pub service: Option<ServiceKind>,
    pub effective: Option<CalendarDate>,
    pub announced: Option<CalendarDate>,
    pub as_of: CalendarDate,
    pub timing: LifecycleEventTiming,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LifecycleEventTiming {
    InEffect,
    Upcoming,
}

/// The lifecycle event of one finding. A runner selection whose runners need different policies
/// holds a proof for each runner, and a runner that several policies cover holds the
/// alternatives, as `AllOf` and `AnyOf` do in the Go implementation.
///
/// - [`policy.go`, lines 30 to 39][go-type]
/// - [`support.go`, lines 147 to 166][go-proof]
///
/// [go-type]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/lifecycle/policy.go#L30-L39
/// [go-proof]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/support.go#L147-L166
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LifecycleProof {
    pub event: LifecycleEvent,
    pub combination: ProofCombination,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProofCombination {
    Single,
    AllOf(Vec<LifecycleProof>),
    AnyOf(Vec<LifecycleProof>),
}

impl LifecycleProof {
    pub fn of(event: LifecycleEvent) -> Self {
        Self {
            event,
            combination: ProofCombination::Single,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LifecycleAssessment {
    pub matched: bool,
    pub severity: Option<NotificationSeverity>,
}

fn assess_event(event: &LifecycleEvent, policies: &[LifecyclePolicy]) -> LifecycleAssessment {
    let mut assessment = LifecycleAssessment {
        matched: false,
        severity: None,
    };
    for policy in policies {
        let service_matches = policy.services.is_empty()
            || event
                .service
                .is_some_and(|service| policy.services.contains(&service));
        if !policy.subjects.contains(&event.subject)
            || !policy.events.contains(&event.kind)
            || !service_matches
        {
            continue;
        }
        assessment.matched = true;
        let Some(effective) = event.effective else {
            continue;
        };
        for notification in &policy.notifications {
            let start = match notification.start {
                NotificationStart::DaysBeforeTheEffectiveDate(days) => effective.days_before(days),
                NotificationStart::OnTheEffectiveDate => effective,
            };
            let start = match event.announced {
                Some(announced) if start < announced => announced,
                Some(_) | None => start,
            };
            if event.as_of >= start {
                assessment.severity = assessment.severity.max(Some(notification.severity));
            }
        }
    }
    assessment
}

/// All of the proofs must be active, and the weakest severity holds. Any of the alternatives may
/// be active, and the strongest severity holds.
///
/// - [`policy.go`, lines 119 to 201][assess]
///
/// [assess]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/lifecycle/policy.go#L119-L201
pub fn assess_lifecycle_proof(
    proof: &LifecycleProof,
    policies: &[LifecyclePolicy],
) -> LifecycleAssessment {
    match &proof.combination {
        ProofCombination::Single => assess_event(&proof.event, policies),
        ProofCombination::AllOf(proofs) => {
            let assessed: Vec<LifecycleAssessment> = proofs
                .iter()
                .map(|proof| assess_lifecycle_proof(proof, policies))
                .collect();
            let every_one_active = assessed.iter().all(|one| one.severity.is_some());
            LifecycleAssessment {
                matched: assessed.iter().all(|one| one.matched),
                severity: if every_one_active {
                    assessed.iter().filter_map(|one| one.severity).min()
                } else {
                    None
                },
            }
        }
        ProofCombination::AnyOf(alternatives) => {
            let assessed: Vec<LifecycleAssessment> = alternatives
                .iter()
                .map(|alternative| assess_lifecycle_proof(alternative, policies))
                .collect();
            LifecycleAssessment {
                matched: assessed.iter().any(|one| one.matched),
                severity: assessed.iter().filter_map(|one| one.severity).max(),
            }
        }
    }
}

/// An event in effect is reported unless a matching policy holds back its notification. An
/// upcoming event is reported once a notification of a matching policy has started. This follows
/// `assessLifecycle` of the Go implementation.
///
/// - [`lifecycle.go`, lines 14 to 75][assess-lifecycle]
///
/// [assess-lifecycle]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/results/policy/lifecycle.go#L14-L75
pub fn lifecycle_event_is_reported(proof: &LifecycleProof, policies: &[LifecyclePolicy]) -> bool {
    let assessment = assess_lifecycle_proof(proof, policies);
    if assessment.severity.is_some() {
        return true;
    }
    let event = &proof.event;
    match event.timing {
        LifecycleEventTiming::Upcoming => false,
        LifecycleEventTiming::InEffect => {
            event.kind == LifecycleEventKind::SupportStarts
                || !assessment.matched
                || event.effective.is_none()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LifecycleEvent, LifecycleEventKind, LifecycleEventTiming, LifecycleNotification,
        LifecyclePolicy, LifecycleProof, LifecycleSubject, NotificationSeverity, NotificationStart,
        ProofCombination, ServerVersion, ServiceKind, WorkflowService, WorkflowServiceProblem,
        assess_lifecycle_proof, lifecycle_event_is_reported,
    };
    use crate::calendar_date::CalendarDate;

    fn date(text: &str) -> CalendarDate {
        CalendarDate::parse(text).unwrap()
    }

    fn event(
        kind: LifecycleEventKind,
        effective: &str,
        timing: LifecycleEventTiming,
    ) -> LifecycleEvent {
        LifecycleEvent {
            subject: LifecycleSubject::Runners,
            kind,
            service: Some(ServiceKind::GitHubCom),
            effective: Some(date(effective)),
            announced: None,
            as_of: date("2026-09-01"),
            timing,
        }
    }

    fn notify_before(days: u32, services: Vec<ServiceKind>) -> LifecyclePolicy {
        LifecyclePolicy {
            id: "notify-early".to_owned(),
            description: "Notify before runner support changes.".to_owned(),
            subjects: vec![LifecycleSubject::Runners],
            events: vec![LifecycleEventKind::SupportEnds],
            services,
            notifications: vec![LifecycleNotification {
                start: NotificationStart::DaysBeforeTheEffectiveDate(days),
                severity: NotificationSeverity::Warning,
            }],
        }
    }

    /// The cases follow `TestAssess` of the Go implementation.
    ///
    /// - [`policy_test.go`, lines 55 to 70][go-cases]
    ///
    /// [go-cases]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/lifecycle/policy_test.go#L55-L70
    #[test]
    fn all_of_takes_the_weakest_proof_and_any_of_the_strongest_alternative() {
        let policies = [LifecyclePolicy {
            notifications: vec![
                LifecycleNotification {
                    start: NotificationStart::DaysBeforeTheEffectiveDate(30),
                    severity: NotificationSeverity::Information,
                },
                LifecycleNotification {
                    start: NotificationStart::OnTheEffectiveDate,
                    severity: NotificationSeverity::Error,
                },
            ],
            ..notify_before(0, Vec::new())
        }];
        let in_effect = |effective: &str| {
            LifecycleProof::of(event(
                LifecycleEventKind::SupportEnds,
                effective,
                LifecycleEventTiming::InEffect,
            ))
        };
        let ended = in_effect("2026-08-01");
        let soon = in_effect("2026-09-20");
        let far = in_effect("2027-06-01");
        let unmatched = LifecycleProof::of(LifecycleEvent {
            subject: LifecycleSubject::ActionRuntimes,
            ..event(
                LifecycleEventKind::SupportEnds,
                "2026-08-01",
                LifecycleEventTiming::InEffect,
            )
        });
        let combined = |combination: fn(Vec<LifecycleProof>) -> ProofCombination,
                        parts: &[&LifecycleProof]| LifecycleProof {
            event: ended.event.clone(),
            combination: combination(parts.iter().map(|part| (*part).clone()).collect()),
        };
        let all_of = |parts: &[&LifecycleProof]| combined(ProofCombination::AllOf, parts);
        let any_of = |parts: &[&LifecycleProof]| combined(ProofCombination::AnyOf, parts);
        let assessed = |proof: &LifecycleProof| {
            let assessment = assess_lifecycle_proof(proof, &policies);
            (
                assessment.matched,
                assessment.severity,
                lifecycle_event_is_reported(proof, &policies),
            )
        };
        similar_asserts::assert_eq!(
            actual: [
                assessed(&all_of(&[&ended, &soon])),
                assessed(&any_of(&[&ended, &soon])),
                assessed(&all_of(&[&ended, &far])),
                assessed(&all_of(&[&ended, &unmatched])),
                assessed(&any_of(&[&far, &unmatched])),
                assessed(&all_of(&[&ended, &ended])),
            ],
            expected: [
                (true, Some(NotificationSeverity::Information), true),
                (true, Some(NotificationSeverity::Error), true),
                (true, None, false),
                (false, None, true),
                (true, None, false),
                (true, Some(NotificationSeverity::Error), true),
            ]
        );
    }

    /// The cases follow `assessLifecycle` of the Go implementation and the
    /// `self-hosted-arm32-support-will-end` fixture, assessed on 2026-09-01.
    #[test]
    fn an_upcoming_event_waits_for_a_notification_and_an_event_in_effect_shows_unless_held_back() {
        let upcoming = event(
            LifecycleEventKind::SupportEnds,
            "2026-09-23",
            LifecycleEventTiming::Upcoming,
        );
        let announced_late = LifecycleEvent {
            announced: Some(date("2026-09-10")),
            ..upcoming.clone()
        };
        let ended = event(
            LifecycleEventKind::SupportEnds,
            "2026-08-23",
            LifecycleEventTiming::InEffect,
        );
        let cases = [
            ("upcoming without a policy", upcoming.clone(), vec![], false),
            (
                "upcoming inside 90 days",
                upcoming.clone(),
                vec![notify_before(90, vec![])],
                true,
            ),
            (
                "upcoming outside 10 days",
                upcoming.clone(),
                vec![notify_before(10, vec![])],
                false,
            ),
            (
                "upcoming before its announcement",
                announced_late,
                vec![notify_before(90, vec![])],
                false,
            ),
            (
                "upcoming on another service",
                upcoming,
                vec![notify_before(90, vec![ServiceKind::GitHubEnterpriseServer])],
                false,
            ),
            ("in effect without a policy", ended.clone(), vec![], true),
            (
                "in effect under a matching policy that has started",
                ended.clone(),
                vec![notify_before(0, vec![])],
                true,
            ),
            (
                "in effect under a matching policy that has not started",
                LifecycleEvent {
                    announced: Some(date("2026-12-01")),
                    ..ended.clone()
                },
                vec![notify_before(0, vec![])],
                false,
            ),
            (
                "in effect without an effective date",
                LifecycleEvent {
                    effective: None,
                    ..ended
                },
                vec![notify_before(0, vec![])],
                true,
            ),
        ];
        let reported: Vec<(&str, bool)> = cases
            .iter()
            .map(|(name, event, policies, _)| {
                (
                    *name,
                    lifecycle_event_is_reported(&LifecycleProof::of(event.clone()), policies),
                )
            })
            .collect();
        let expected: Vec<(&str, bool)> = cases
            .iter()
            .map(|(name, _, _, expected)| (*name, *expected))
            .collect();
        similar_asserts::assert_eq!(actual: reported, expected: expected);
    }

    #[test]
    fn a_server_version_compares_by_its_numbers() {
        let version = |text| ServerVersion::parse(text);
        similar_asserts::assert_eq!(
            actual: (
                version("3.14").zip(version("3.9")).map(|(left, right)| left.compare(&right)),
                version("3.14.0").zip(version("3.14")).map(|(left, right)| left.compare(&right)),
                version("3"),
                version("3.x"),
                version("3.1.2.4"),
            ),
            expected: (
                Some(std::cmp::Ordering::Greater),
                Some(std::cmp::Ordering::Equal),
                None,
                None,
                None,
            )
        );
    }

    #[test]
    fn a_service_is_a_known_kind_and_only_an_enterprise_server_takes_a_version() {
        let parsed = |kind: &str, version: &str| WorkflowService::parse(kind, version);
        similar_asserts::assert_eq!(
            actual: [
                parsed("", ""),
                parsed("unknown", ""),
                parsed("github.com", ""),
                parsed("github-data-residency", ""),
                parsed("ghes", ""),
                parsed("ghes", "3.14"),
                parsed("gitlab", ""),
                parsed("github.com", "3.14"),
                parsed("", "3.14"),
                parsed("ghes", "3"),
            ],
            expected: [
                Ok(WorkflowService::Unknown),
                Ok(WorkflowService::Unknown),
                Ok(WorkflowService::GitHubCom),
                Ok(WorkflowService::GitHubDataResidency),
                Ok(WorkflowService::GitHubEnterpriseServer { version: None }),
                Ok(WorkflowService::GitHubEnterpriseServer {
                    version: ServerVersion::parse("3.14")
                }),
                Err(WorkflowServiceProblem::UnknownKind("gitlab".to_owned())),
                Err(WorkflowServiceProblem::VersionWithoutEnterpriseServer {
                    kind: "github.com".to_owned()
                }),
                Err(WorkflowServiceProblem::VersionWithoutEnterpriseServer {
                    kind: String::new()
                }),
                Err(WorkflowServiceProblem::InvalidVersion("3".to_owned())),
            ]
        );
    }
}
