use crate::runner_inventory_and_support_lifecycle::calendar_date::CalendarDate;
use crate::runner_inventory_and_support_lifecycle::lifecycle::LifecycleEvent;
use crate::runner_inventory_and_support_lifecycle::lifecycle::LifecycleEventKind;
use crate::runner_inventory_and_support_lifecycle::lifecycle::LifecycleEventTiming;
use crate::runner_inventory_and_support_lifecycle::lifecycle::LifecycleProof;
use crate::runner_inventory_and_support_lifecycle::lifecycle::LifecycleSubject;
use crate::runner_inventory_and_support_lifecycle::lifecycle::ProofCombination;
use crate::runner_inventory_and_support_lifecycle::lifecycle::ServerVersion;
use crate::runner_inventory_and_support_lifecycle::lifecycle::ServiceKind;
use crate::runner_inventory_and_support_lifecycle::lifecycle::WorkflowService;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunnerHostingKind {
    Hosted,
    SelfHosted,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunnerOperatingSystemKind {
    Linux,
    MacOs,
    Windows,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RunnerCandidate {
    pub hosting: RunnerHostingKind,
    pub operating_system: RunnerOperatingSystemKind,
    pub architecture: Option<String>,
}

/// The architecture names follow `NormalizeArchitecture` of the Go implementation.
///
/// - [`support_validation.go`, lines 96 to 107][normalize-architecture]
///
/// [normalize-architecture]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/runnerapi/support_validation.go#L96-L107
pub fn normalized_architecture(architecture: &str) -> String {
    let lowercase = architecture.to_ascii_lowercase();
    match lowercase.as_str() {
        "arm" | "armv7" | "armv7l" => "arm32".to_owned(),
        "aarch64" => "arm64".to_owned(),
        "amd64" | "x86_64" => "x64".to_owned(),
        _ => lowercase,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RunnerCapability {
    JobExecution,
    NativeAarch32Userspace,
    Unrecognized(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SupportState {
    Unknown,
    Supported,
    Deprecated,
    Unsupported,
}

impl SupportState {
    pub fn name(self) -> &'static str {
        match self {
            Self::Unknown => "",
            Self::Supported => "supported",
            Self::Deprecated => "deprecated",
            Self::Unsupported => "unsupported",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SupportChange {
    pub on: CalendarDate,
    pub state: SupportState,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct ServiceScope {
    pub kind: Option<ServiceKind>,
    pub minimum_version: Option<ServerVersion>,
    pub version_before: Option<ServerVersion>,
}

impl ServiceScope {
    fn includes(&self, service: &WorkflowService) -> bool {
        let Some(kind) = self.kind else {
            return true;
        };
        if service.kind() != Some(kind) {
            return false;
        }
        if self.minimum_version.is_none() && self.version_before.is_none() {
            return true;
        }
        let Some(version) = service.version() else {
            return false;
        };
        self.minimum_version
            .as_ref()
            .is_none_or(|minimum| version.compare(minimum).is_ge())
            && self
                .version_before
                .as_ref()
                .is_none_or(|before| version.compare(before).is_lt())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RunnerSupportPolicy {
    pub id: String,
    pub description: String,
    pub url: String,
    pub capability: RunnerCapability,
    pub service: ServiceScope,
    pub hosting: Vec<RunnerHostingKind>,
    pub operating_systems: Vec<RunnerOperatingSystemKind>,
    pub architectures: Vec<String>,
    pub initial: SupportState,
    pub changes: Vec<SupportChange>,
    pub announced: Option<CalendarDate>,
}

impl RunnerSupportPolicy {
    fn matches(&self, candidate: &RunnerCandidate) -> bool {
        let hosting = self.hosting.is_empty()
            || (candidate.hosting != RunnerHostingKind::Unknown
                && self.hosting.contains(&candidate.hosting));
        let operating_system = self.operating_systems.is_empty()
            || (candidate.operating_system != RunnerOperatingSystemKind::Unknown
                && self.operating_systems.contains(&candidate.operating_system));
        let architecture = self.architectures.is_empty()
            || candidate.architecture.as_ref().is_some_and(|architecture| {
                self.architectures
                    .contains(&normalized_architecture(architecture))
            });
        hosting && operating_system && architecture
    }

    fn state_on(
        &self,
        date: CalendarDate,
    ) -> (SupportState, Option<CalendarDate>, Option<SupportChange>) {
        let mut state = self.initial;
        let mut effective = None;
        for change in &self.changes {
            if change.on > date {
                return (state, effective, Some(*change));
            }
            state = change.state;
            effective = Some(change.on);
        }
        (state, effective, None)
    }

    fn upcoming_change(&self, date: CalendarDate, state: SupportState) -> Option<SupportChange> {
        for change in self.changes.iter().filter(|change| change.on > date) {
            match change.state {
                SupportState::Unsupported => return Some(*change),
                SupportState::Supported => {
                    return (state == SupportState::Unknown).then_some(*change);
                }
                SupportState::Unknown => return None,
                SupportState::Deprecated => {}
            }
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RunnerSupportCatalog {
    pub policies: Vec<RunnerSupportPolicy>,
    pub fresh_and_complete: bool,
}

const NODE_RETIREMENT_URL: &str =
    "https://github.blog/changelog/2026-09-23-node-20-is-no-longer-available-in-github-actions/";
const ARM_RETIREMENT_URL: &str =
    "https://github.blog/changelog/2026-11-12-actions-for-arm32-linux-windows-retirement/";

fn builtin_date(text: &str) -> Option<CalendarDate> {
    CalendarDate::parse(text)
}

/// The policies follow `builtinSupport` of the Go implementation and the two GitHub changelog
/// entries it cites.
///
/// - [`support.go`, lines 23 to 56][builtin-support]
/// - The announcement dates: [`support.go`, lines 177 to 182][announced]
///
/// [builtin-support]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/support.go#L23-L56
/// [announced]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/support.go#L177-L182
pub fn builtin_runner_support_catalog() -> RunnerSupportCatalog {
    let retired = || -> Vec<SupportChange> {
        builtin_date("2026-09-23")
            .map(|on| SupportChange {
                on,
                state: SupportState::Unsupported,
            })
            .into_iter()
            .collect()
    };
    let deadline = || -> Vec<SupportChange> {
        [
            ("2026-11-12", SupportState::Deprecated),
            ("2026-12-08", SupportState::Unsupported),
        ]
        .into_iter()
        .filter_map(|(on, state)| builtin_date(on).map(|on| SupportChange { on, state }))
        .collect()
    };
    let service = |kind| ServiceScope {
        kind: Some(kind),
        minimum_version: None,
        version_before: None,
    };
    let hosted_linux_and_windows = vec![
        RunnerOperatingSystemKind::Linux,
        RunnerOperatingSystemKind::Windows,
    ];
    RunnerSupportCatalog {
        fresh_and_complete: true,
        policies: vec![
            RunnerSupportPolicy {
                id: "github-self-hosted-arm32".to_owned(),
                description: "self-hosted ARM32 runners on GitHub.com".to_owned(),
                url: NODE_RETIREMENT_URL.to_owned(),
                capability: RunnerCapability::JobExecution,
                service: service(ServiceKind::GitHubCom),
                hosting: vec![RunnerHostingKind::SelfHosted],
                operating_systems: Vec::new(),
                architectures: vec!["arm32".to_owned()],
                initial: SupportState::Unknown,
                changes: retired(),
                announced: builtin_date("2026-08-25"),
            },
            RunnerSupportPolicy {
                id: "data-residency-self-hosted-arm32".to_owned(),
                description: "self-hosted ARM32 runners on GitHub with Data Residency".to_owned(),
                url: NODE_RETIREMENT_URL.to_owned(),
                capability: RunnerCapability::JobExecution,
                service: service(ServiceKind::GitHubDataResidency),
                hosting: vec![RunnerHostingKind::SelfHosted],
                operating_systems: Vec::new(),
                architectures: vec!["arm32".to_owned()],
                initial: SupportState::Unknown,
                changes: retired(),
                announced: builtin_date("2026-08-25"),
            },
            RunnerSupportPolicy {
                id: "github-hosted-arm32".to_owned(),
                description: "ARM32 job execution on GitHub-hosted Linux and Windows runners"
                    .to_owned(),
                url: ARM_RETIREMENT_URL.to_owned(),
                capability: RunnerCapability::JobExecution,
                service: service(ServiceKind::GitHubCom),
                hosting: vec![RunnerHostingKind::Hosted],
                operating_systems: hosted_linux_and_windows.clone(),
                architectures: vec!["arm32".to_owned()],
                initial: SupportState::Unknown,
                changes: deadline(),
                announced: builtin_date("2026-11-12"),
            },
            RunnerSupportPolicy {
                id: "github-hosted-aarch32-userspace".to_owned(),
                description: "native AArch32 userspace on GitHub-hosted Linux and Windows runners"
                    .to_owned(),
                url: ARM_RETIREMENT_URL.to_owned(),
                capability: RunnerCapability::NativeAarch32Userspace,
                service: service(ServiceKind::GitHubCom),
                hosting: vec![RunnerHostingKind::Hosted],
                operating_systems: hosted_linux_and_windows,
                architectures: Vec::new(),
                initial: SupportState::Unknown,
                changes: deadline(),
                announced: builtin_date("2026-11-12"),
            },
        ],
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerSupportProblem<'catalog> {
    pub policy: &'catalog RunnerSupportPolicy,
    pub state: SupportState,
    pub effective: Option<CalendarDate>,
    pub next: Option<SupportChange>,
    pub proof: LifecycleProof,
}

/// The problems follow `supportProblems` of the Go implementation. A policy in effect is a
/// current problem once the policies in effect together cover every candidate. A policy that
/// covers only some candidates carries a proof for each candidate, with the policies that cover
/// that candidate as alternatives. A future change is an upcoming problem when one policy sets it
/// for every candidate.
///
/// - [`support.go`, lines 75 to 166][support-problems]
/// - [`support.go`, lines 188 to 230][candidate-matching]
///
/// [support-problems]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/support.go#L75-L166
/// [candidate-matching]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/support.go#L188-L230
pub fn runner_support_problems<'catalog>(
    catalog: &'catalog RunnerSupportCatalog,
    candidates: &[RunnerCandidate],
    service: &WorkflowService,
    as_of: CalendarDate,
) -> Vec<RunnerSupportProblem<'catalog>> {
    if !catalog.fresh_and_complete || candidates.is_empty() {
        return Vec::new();
    }
    let policies: Vec<&RunnerSupportPolicy> = catalog
        .policies
        .iter()
        .filter(|policy| {
            policy.capability == RunnerCapability::JobExecution && policy.service.includes(service)
        })
        .collect();
    let mut problems = current_problems(&policies, candidates, service, as_of);
    for policy in &policies {
        let (state, effective, _) = policy.state_on(as_of);
        if matches!(state, SupportState::Deprecated | SupportState::Unsupported) {
            continue;
        }
        let Some(next) = policy.upcoming_change(as_of, state) else {
            continue;
        };
        if candidates.iter().all(|candidate| policy.matches(candidate)) {
            problems.push(RunnerSupportProblem {
                policy,
                state,
                effective,
                next: Some(next),
                proof: LifecycleProof::of(event_of(
                    policy,
                    state,
                    effective,
                    Some(next),
                    service,
                    as_of,
                    LifecycleEventTiming::Upcoming,
                )),
            });
        }
    }
    problems
}

fn current_problems<'catalog>(
    policies: &[&'catalog RunnerSupportPolicy],
    candidates: &[RunnerCandidate],
    service: &WorkflowService,
    as_of: CalendarDate,
) -> Vec<RunnerSupportProblem<'catalog>> {
    let mut covered = vec![false; candidates.len()];
    let mut matched: Vec<(RunnerSupportProblem<'catalog>, bool)> = Vec::new();
    for policy in policies {
        let (state, effective, next) = policy.state_on(as_of);
        if !matches!(state, SupportState::Deprecated | SupportState::Unsupported) {
            continue;
        }
        let mut found = false;
        let mut every_candidate = true;
        for (candidate, covered) in candidates.iter().zip(covered.iter_mut()) {
            if policy.matches(candidate) {
                *covered = true;
                found = true;
            } else {
                every_candidate = false;
            }
        }
        if found {
            let event = event_of(
                policy,
                state,
                effective,
                next,
                service,
                as_of,
                LifecycleEventTiming::InEffect,
            );
            matched.push((
                RunnerSupportProblem {
                    policy,
                    state,
                    effective,
                    next,
                    proof: LifecycleProof::of(event),
                },
                every_candidate,
            ));
        }
    }
    if covered.contains(&false) {
        return Vec::new();
    }
    let proof: Vec<LifecycleProof> = candidates
        .iter()
        .filter_map(|candidate| {
            let alternatives: Vec<LifecycleProof> = matched
                .iter()
                .filter(|(problem, _)| problem.policy.matches(candidate))
                .map(|(problem, _)| problem.proof.clone())
                .collect();
            match alternatives.as_slice() {
                [] => None,
                [only] => Some(only.clone()),
                [first, ..] => Some(LifecycleProof {
                    event: first.event.clone(),
                    combination: ProofCombination::AnyOf(alternatives.clone()),
                }),
            }
        })
        .collect();
    matched
        .into_iter()
        .map(|(mut problem, every_candidate)| {
            if !every_candidate {
                problem.proof.combination = ProofCombination::AllOf(proof.clone());
            }
            problem
        })
        .collect()
}

fn event_of(
    policy: &RunnerSupportPolicy,
    state: SupportState,
    effective: Option<CalendarDate>,
    next: Option<SupportChange>,
    service: &WorkflowService,
    as_of: CalendarDate,
    timing: LifecycleEventTiming,
) -> LifecycleEvent {
    let (kind, effective) = match (timing, state) {
        (LifecycleEventTiming::InEffect, SupportState::Unsupported) => match (effective, next) {
            (
                None,
                Some(SupportChange {
                    on,
                    state: SupportState::Supported,
                }),
            ) => (LifecycleEventKind::SupportStarts, Some(on)),
            (effective, _) => (LifecycleEventKind::SupportEnds, effective),
        },
        (LifecycleEventTiming::InEffect, SupportState::Deprecated) => (
            LifecycleEventKind::SupportEnds,
            policy
                .upcoming_change(as_of, state)
                .filter(|change| change.state == SupportState::Unsupported)
                .map(|change| change.on),
        ),
        (LifecycleEventTiming::InEffect, SupportState::Unknown | SupportState::Supported) => {
            (LifecycleEventKind::SupportEnds, None)
        }
        (LifecycleEventTiming::Upcoming, _) => match next {
            Some(SupportChange {
                on,
                state: SupportState::Supported,
            }) => (LifecycleEventKind::SupportStarts, Some(on)),
            Some(SupportChange {
                on,
                state: SupportState::Unsupported,
            }) => (LifecycleEventKind::SupportEnds, Some(on)),
            Some(SupportChange {
                state: SupportState::Unknown | SupportState::Deprecated,
                ..
            })
            | None => (LifecycleEventKind::SupportEnds, None),
        },
    };
    LifecycleEvent {
        subject: LifecycleSubject::Runners,
        name: policy.id.clone(),
        source: policy.url.clone(),
        kind,
        service: service.kind(),
        effective,
        announced: policy.announced,
        as_of,
        timing,
    }
}

#[cfg(test)]
mod tests {
    use super::RunnerCandidate;
    use super::RunnerCapability;
    use super::RunnerHostingKind;
    use super::RunnerOperatingSystemKind;
    use super::RunnerSupportCatalog;
    use super::RunnerSupportPolicy;
    use super::ServiceScope;
    use super::SupportChange;
    use super::SupportState;
    use super::builtin_runner_support_catalog;
    use super::normalized_architecture;
    use super::runner_support_problems;
    use crate::runner_inventory_and_support_lifecycle::calendar_date::CalendarDate;
    use crate::runner_inventory_and_support_lifecycle::lifecycle::LifecycleEventKind;
    use crate::runner_inventory_and_support_lifecycle::lifecycle::LifecycleEventTiming;
    use crate::runner_inventory_and_support_lifecycle::lifecycle::ProofCombination;
    use crate::runner_inventory_and_support_lifecycle::lifecycle::WorkflowService;

    fn date(text: &str) -> CalendarDate {
        CalendarDate::parse(text).unwrap()
    }

    fn self_hosted(architecture: &str) -> RunnerCandidate {
        RunnerCandidate {
            hosting: RunnerHostingKind::SelfHosted,
            operating_system: RunnerOperatingSystemKind::Linux,
            architecture: Some(architecture.to_owned()),
        }
    }

    fn gpu_catalog(initial: SupportState, changes: Vec<SupportChange>) -> RunnerSupportCatalog {
        RunnerSupportCatalog {
            fresh_and_complete: true,
            policies: vec![RunnerSupportPolicy {
                id: "gpu-support".to_owned(),
                description: "self-hosted GPU runners".to_owned(),
                url: "https://example.com/support".to_owned(),
                capability: RunnerCapability::JobExecution,
                service: ServiceScope::default(),
                hosting: vec![RunnerHostingKind::SelfHosted],
                operating_systems: Vec::new(),
                architectures: Vec::new(),
                initial,
                changes,
                announced: None,
            }],
        }
    }

    type ProblemParts = (
        String,
        SupportState,
        LifecycleEventKind,
        LifecycleEventTiming,
        Option<String>,
    );

    fn problems(
        catalog: &RunnerSupportCatalog,
        candidates: &[RunnerCandidate],
        service: &WorkflowService,
        as_of: &str,
    ) -> Vec<ProblemParts> {
        runner_support_problems(catalog, candidates, service, date(as_of))
            .into_iter()
            .map(|problem| {
                (
                    problem.policy.id.clone(),
                    problem.state,
                    problem.proof.event.kind,
                    problem.proof.event.timing,
                    problem
                        .proof
                        .event
                        .effective
                        .map(|effective| effective.to_string()),
                )
            })
            .collect()
    }

    /// The cases follow the `runner-support` fixtures of the Go implementation.
    #[test]
    fn the_builtin_catalog_ends_arm32_support_on_github_com() {
        let catalog = builtin_runner_support_catalog();
        let github = WorkflowService::GitHubCom;
        similar_asserts::assert_eq!(
            actual: problems(&catalog, &[self_hosted("arm")], &github, "2026-12-08"),
            expected: [(
                "github-self-hosted-arm32".to_owned(),
                SupportState::Unsupported,
                LifecycleEventKind::SupportEnds,
                LifecycleEventTiming::InEffect,
                Some("2026-09-23".to_owned())
            )]
        );
        similar_asserts::assert_eq!(
            actual: problems(&catalog, &[self_hosted("armv7")], &github, "2026-09-01"),
            expected: [(
                "github-self-hosted-arm32".to_owned(),
                SupportState::Unknown,
                LifecycleEventKind::SupportEnds,
                LifecycleEventTiming::Upcoming,
                Some("2026-09-23".to_owned())
            )]
        );
        let hosted_arm32 = RunnerCandidate {
            hosting: RunnerHostingKind::Hosted,
            operating_system: RunnerOperatingSystemKind::Linux,
            architecture: Some("arm32".to_owned()),
        };
        similar_asserts::assert_eq!(
            actual: problems(&catalog, &[hosted_arm32], &github, "2026-11-20"),
            expected: [(
                "github-hosted-arm32".to_owned(),
                SupportState::Deprecated,
                LifecycleEventKind::SupportEnds,
                LifecycleEventTiming::InEffect,
                Some("2026-12-08".to_owned())
            )]
        );
        similar_asserts::assert_eq!(
            actual: (
                problems(&catalog, &[self_hosted("arm")], &WorkflowService::Unknown, "2026-12-08"),
                problems(&catalog, &[self_hosted("arm64")], &github, "2026-12-08"),
                problems(
                    &catalog,
                    &[self_hosted("arm"), self_hosted("x64")],
                    &github,
                    "2026-12-08"
                ),
            ),
            expected: (Vec::new(), Vec::new(), Vec::new())
        );
    }

    #[test]
    fn a_snapshot_policy_reports_its_state_and_its_next_change() {
        let starts = || {
            vec![SupportChange {
                on: date("2027-01-01"),
                state: SupportState::Supported,
            }]
        };
        let candidate = [self_hosted("x64")];
        let unknown = WorkflowService::Unknown;
        let cases = [
            (
                gpu_catalog(SupportState::Deprecated, Vec::new()),
                (
                    SupportState::Deprecated,
                    LifecycleEventKind::SupportEnds,
                    LifecycleEventTiming::InEffect,
                    None,
                ),
            ),
            (
                gpu_catalog(SupportState::Unsupported, starts()),
                (
                    SupportState::Unsupported,
                    LifecycleEventKind::SupportStarts,
                    LifecycleEventTiming::InEffect,
                    Some("2027-01-01".to_owned()),
                ),
            ),
            (
                gpu_catalog(SupportState::Unsupported, Vec::new()),
                (
                    SupportState::Unsupported,
                    LifecycleEventKind::SupportEnds,
                    LifecycleEventTiming::InEffect,
                    None,
                ),
            ),
            (
                gpu_catalog(SupportState::Unknown, starts()),
                (
                    SupportState::Unknown,
                    LifecycleEventKind::SupportStarts,
                    LifecycleEventTiming::Upcoming,
                    Some("2027-01-01".to_owned()),
                ),
            ),
        ];
        for (catalog, (state, kind, timing, effective)) in cases {
            similar_asserts::assert_eq!(
                actual: problems(&catalog, &candidate, &unknown, "2026-12-08"),
                expected: [("gpu-support".to_owned(), state, kind, timing, effective)]
            );
        }
        similar_asserts::assert_eq!(
            actual: problems(
                &RunnerSupportCatalog {
                    fresh_and_complete: false,
                    ..gpu_catalog(SupportState::Deprecated, Vec::new())
                },
                &candidate,
                &unknown,
                "2026-12-08"
            ),
            expected: []
        );
    }

    #[test]
    fn an_architecture_spelling_reads_as_its_go_name() {
        similar_asserts::assert_eq!(
            actual: ["ARM", "armv7l", "aarch64", "AMD64", "x86_64", "riscv64"]
                .map(normalized_architecture),
            expected: ["arm32", "arm32", "arm64", "x64", "x64", "riscv64"].map(str::to_owned)
        );
    }

    fn architecture_policy(
        id: &str,
        architecture: &str,
        initial: SupportState,
    ) -> RunnerSupportPolicy {
        RunnerSupportPolicy {
            id: id.to_owned(),
            architectures: vec![architecture.to_owned()],
            initial,
            ..gpu_catalog(initial, Vec::new()).policies.remove(0)
        }
    }

    fn catalog_of(policies: Vec<RunnerSupportPolicy>) -> RunnerSupportCatalog {
        RunnerSupportCatalog {
            fresh_and_complete: true,
            policies,
        }
    }

    /// The policy of each current problem with the number of alternatives in the proof of each
    /// candidate. A problem that covers every candidate itself has no proof.
    fn proof_shapes(
        policies: Vec<RunnerSupportPolicy>,
        candidates: &[RunnerCandidate],
    ) -> Vec<(String, Vec<usize>)> {
        runner_support_problems(
            &catalog_of(policies),
            candidates,
            &WorkflowService::Unknown,
            date("2026-12-08"),
        )
        .into_iter()
        .map(|problem| {
            let shape = match &problem.proof.combination {
                ProofCombination::AllOf(each) => each
                    .iter()
                    .map(|candidate| match &candidate.combination {
                        ProofCombination::AnyOf(alternatives) => alternatives.len(),
                        ProofCombination::Single | ProofCombination::AllOf(_) => 1,
                    })
                    .collect(),
                ProofCombination::Single | ProofCombination::AnyOf(_) => Vec::new(),
            };
            (problem.policy.id.clone(), shape)
        })
        .collect()
    }

    #[test]
    fn current_problems_need_every_candidate_covered_and_carry_a_proof_for_each_candidate() {
        let arm32 = self_hosted("arm");
        let arm64 = self_hosted("arm64");
        let x64 = self_hosted("x64");
        let unsupported_arm32 = architecture_policy("arm32", "arm32", SupportState::Unsupported);
        let unsupported_arm64 = architecture_policy("arm64", "arm64", SupportState::Unsupported);
        let unsupported_self_hosted = RunnerSupportPolicy {
            id: "self-hosted".to_owned(),
            ..gpu_catalog(SupportState::Unsupported, Vec::new())
                .policies
                .remove(0)
        };
        let shape = |policy: &str, proof: &[usize]| (policy.to_owned(), proof.to_vec());
        similar_asserts::assert_eq!(
            actual: [
                proof_shapes(vec![unsupported_arm32.clone()], std::slice::from_ref(&arm32)),
                proof_shapes(vec![unsupported_arm32.clone()], &[arm32.clone(), x64.clone()]),
                proof_shapes(
                    vec![unsupported_arm32.clone(), unsupported_arm64],
                    &[arm32.clone(), arm64]
                ),
                proof_shapes(vec![unsupported_self_hosted, unsupported_arm32], &[arm32, x64]),
            ],
            expected: [
                vec![shape("arm32", &[])],
                Vec::new(),
                vec![shape("arm32", &[1, 1]), shape("arm64", &[1, 1])],
                vec![shape("self-hosted", &[]), shape("arm32", &[2, 1])],
            ]
        );
    }

    #[test]
    fn an_upcoming_change_is_a_problem_only_when_its_policy_covers_every_candidate() {
        let ending = |architecture: &str| RunnerSupportPolicy {
            changes: vec![SupportChange {
                on: date("2027-01-01"),
                state: SupportState::Unsupported,
            }],
            ..architecture_policy("ending", architecture, SupportState::Supported)
        };
        let upcoming = |policy: RunnerSupportPolicy, candidates: &[RunnerCandidate]| {
            runner_support_problems(
                &catalog_of(vec![policy]),
                candidates,
                &WorkflowService::Unknown,
                date("2026-12-08"),
            )
            .into_iter()
            .map(|problem| (problem.proof.event.timing, problem.proof.combination))
            .collect::<Vec<_>>()
        };
        similar_asserts::assert_eq!(
            actual: [
                upcoming(ending("arm32"), &[self_hosted("arm")]),
                upcoming(ending("arm32"), &[self_hosted("arm"), self_hosted("x64")]),
            ],
            expected: [
                vec![(LifecycleEventTiming::Upcoming, ProofCombination::Single)],
                Vec::new(),
            ]
        );
    }
}
