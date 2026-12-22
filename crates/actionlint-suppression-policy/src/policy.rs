use std::collections::BTreeMap;

use actionlint_diagnostic::{
    Blocking, Completeness, Diagnostic, DiagnosticCode, DiagnosticWording, EvaluationPoint, Fix,
    FixApplicability, IncompleteRuleAnalysis, InvalidIdentifier, Location, RuleId, Severity,
    TextEdit,
};
use actionlint_glob_matching::{
    FilterPattern, FilterPatternKind, FilterPatternProblems, parse_filter_pattern,
};
use actionlint_project_model::{
    DocumentOrigin, Project, ProjectDocument, evaluation_point, step_sequences_of,
    steps_in_sequence,
};
use actionlint_rule_api::{
    DeclaredCode, InvalidRuleDeclaration, RuleCode, RuleDeclaration, RuleDefaultState,
};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_model::{Document, JobKind, StepExecution, Templated};

use crate::call_chain_outcome::{
    CallChainOutcome, OriginGuards, call_chain_outcome, caller_establishes_the_failure,
    outcome_through_the_origin_step,
};
use crate::directives::{
    DirectiveDefect, DirectivePlacement, LineRange, RuleCheck, SuppressionDirective,
    SuppressionSelector, directives_of, line_of,
};

pub const INLINE_SUPPRESSION_RULE: &str = "inline-suppression";
pub const UNUSED_SUPPRESSION_RULE: &str = "unused-suppression";
pub const FORBIDDEN_SUPPRESSION_RULE: &str = "forbidden-suppression";

pub const INVALID_SUPPRESSION_DIRECTIVE: RuleCode =
    RuleCode::new("invalid-suppression-directive", Severity::Error);
pub const UNUSED_SUPPRESSION_SELECTOR: RuleCode =
    RuleCode::new("unused-suppression-selector", Severity::Information)
        .reporting_text_without_effect();
pub const UNUSED_CONFIGURED_IGNORE: RuleCode =
    RuleCode::new("unused-configured-ignore", Severity::Information)
        .reporting_text_without_effect();
pub const FORBIDDEN_SUPPRESSION: RuleCode = RuleCode::new("forbidden-suppression", Severity::Error);

pub const SUPPRESSION_POLICY_RULE_CODES: [(&str, &RuleCode); 4] = [
    (INLINE_SUPPRESSION_RULE, &INVALID_SUPPRESSION_DIRECTIVE),
    (UNUSED_SUPPRESSION_RULE, &UNUSED_SUPPRESSION_SELECTOR),
    (UNUSED_SUPPRESSION_RULE, &UNUSED_CONFIGURED_IGNORE),
    (FORBIDDEN_SUPPRESSION_RULE, &FORBIDDEN_SUPPRESSION),
];

pub fn suppression_policy_rule_declarations() -> Result<Vec<RuleDeclaration>, InvalidRuleDeclaration>
{
    [
        INLINE_SUPPRESSION_RULE,
        UNUSED_SUPPRESSION_RULE,
        FORBIDDEN_SUPPRESSION_RULE,
    ]
    .into_iter()
    .map(|rule| {
        let codes = SUPPRESSION_POLICY_RULE_CODES
            .iter()
            .filter(|(owner, _)| *owner == rule)
            .map(|(_, code)| {
                DeclaredCode::declaring(code).map_err(InvalidRuleDeclaration::InvalidCode)
            })
            .collect::<Result<Vec<_>, _>>()?;
        RuleDeclaration::new(
            RuleId::new(rule).map_err(InvalidRuleDeclaration::InvalidRuleId)?,
            "the suppression policy",
            "SuppressionPolicy",
            codes,
            Vec::new(),
        )
    })
    .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuleState {
    Enabled,
    EnabledWithSeverity(Severity),
    Disabled,
}

impl RuleState {
    pub fn is_enabled(self) -> bool {
        match self {
            Self::Enabled | Self::EnabledWithSeverity(_) => true,
            Self::Disabled => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuleEnablement {
    states: BTreeMap<RuleId, RuleState>,
    code_states: BTreeMap<(RuleId, DiagnosticCode), RuleState>,
}

impl RuleEnablement {
    pub fn every_rule_enabled() -> Self {
        Self::default()
    }

    pub fn defaults_declared_by(declarations: &[RuleDeclaration]) -> Self {
        declarations
            .iter()
            .fold(Self::every_rule_enabled(), |enablement, declaration| {
                let enablement = match declaration.default_state() {
                    RuleDefaultState::EnabledByDefault => enablement,
                    RuleDefaultState::DisabledUntilTheConfigurationEnablesIt => {
                        enablement.with_state(declaration.id().clone(), RuleState::Disabled)
                    }
                };
                declaration
                    .codes()
                    .iter()
                    .fold(enablement, |enablement, code| match code.default_state {
                        RuleDefaultState::EnabledByDefault => enablement,
                        RuleDefaultState::DisabledUntilTheConfigurationEnablesIt => enablement
                            .with_code_state(
                                declaration.id().clone(),
                                code.code.clone(),
                                RuleState::Disabled,
                            ),
                    })
            })
    }

    /// Every rule and every code has `state`, as a preset sets it.
    pub fn with_state_of_every_rule_and_code(
        self,
        rules: impl IntoIterator<Item = RuleId>,
        state: RuleState,
    ) -> Self {
        rules.into_iter().fold(
            Self {
                code_states: Default::default(),
                ..self
            },
            |enablement, rule| enablement.with_state(rule, state),
        )
    }

    pub fn with_state(mut self, rule: RuleId, state: RuleState) -> Self {
        self.states.insert(rule, state);
        self
    }

    pub fn state_of(&self, rule: &RuleId) -> RuleState {
        self.states.get(rule).copied().unwrap_or(RuleState::Enabled)
    }

    pub fn configured_states(&self) -> impl Iterator<Item = (&RuleId, RuleState)> {
        self.states.iter().map(|(rule, state)| (rule, *state))
    }

    pub fn with_code_state(mut self, rule: RuleId, code: DiagnosticCode, state: RuleState) -> Self {
        self.code_states.insert((rule, code), state);
        self
    }

    pub fn state_of_code(&self, rule: &RuleId, code: &DiagnosticCode) -> RuleState {
        let rule_state = self.state_of(rule);
        match self.state_set_for_code(rule, code) {
            _ if rule_state == RuleState::Disabled => RuleState::Disabled,
            Some(state @ (RuleState::Disabled | RuleState::EnabledWithSeverity(_))) => state,
            Some(RuleState::Enabled) | None => rule_state,
        }
    }

    pub fn state_set_for_code(&self, rule: &RuleId, code: &DiagnosticCode) -> Option<RuleState> {
        self.code_states.get(&(rule.clone(), code.clone())).copied()
    }

    pub fn configured_code_states(
        &self,
    ) -> impl Iterator<Item = (&RuleId, &DiagnosticCode, RuleState)> {
        self.code_states
            .iter()
            .map(|((rule, code), state)| (rule, code, *state))
    }

    pub fn completeness_of_enabled_rules(&self, completeness: Completeness) -> Completeness {
        completeness.retaining_rules(|rule| self.state_of(rule).is_enabled())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForbiddenRules {
    EveryRule,
    ListedChecks(Vec<RuleCheck>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ForbiddenSuppressionReporting {
    ReportSuppressionAndKeepFinding,
    ReportSuppressionAndSuppressFinding,
    KeepFindingWithoutReport,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SuppressionPermission {
    #[default]
    Allowed,
    Forbidden {
        rules: ForbiddenRules,
        reporting: ForbiddenSuppressionReporting,
    },
}

impl SuppressionPermission {
    fn forbids(&self, selected: &[RuleCheck]) -> Option<ForbiddenSuppressionReporting> {
        match self {
            Self::Allowed => None,
            Self::Forbidden {
                rules: ForbiddenRules::EveryRule,
                reporting,
            } => (!selected.is_empty()).then_some(*reporting),
            Self::Forbidden {
                rules: ForbiddenRules::ListedChecks(checks),
                reporting,
            } => selected
                .iter()
                .any(|selected| checks.iter().any(|check| check.overlaps(selected)))
                .then_some(*reporting),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSelector {
    text: String,
    pattern: FilterPattern,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoreLocation {
    file: Option<FileSelector>,
    job: Option<String>,
    step: Option<String>,
    uses: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IgnoreLocationDefect {
    NoSelector,
    InvalidFilePattern(FilterPatternProblems),
}

impl IgnoreLocation {
    pub fn new(
        file: Option<&str>,
        job: Option<&str>,
        step: Option<&str>,
        uses: Option<&str>,
    ) -> Result<Self, IgnoreLocationDefect> {
        if file.is_none() && job.is_none() && step.is_none() && uses.is_none() {
            return Err(IgnoreLocationDefect::NoSelector);
        }
        let file = file
            .map(|text| {
                parse_filter_pattern(text, FilterPatternKind::RepositoryFilePath)
                    .map(|pattern| FileSelector {
                        text: text.to_owned(),
                        pattern,
                    })
                    .map_err(IgnoreLocationDefect::InvalidFilePattern)
            })
            .transpose()?;
        Ok(Self {
            file,
            job: job.map(str::to_owned),
            step: step.map(str::to_owned),
            uses: uses.map(str::to_owned),
        })
    }

    fn describe(&self) -> String {
        [
            self.file
                .as_ref()
                .map(|file| format!("file \"{}\"", file.text)),
            self.job.as_ref().map(|job| format!("job \"{job}\"")),
            self.step.as_ref().map(|step| format!("step \"{step}\"")),
            self.uses.as_ref().map(|uses| format!("uses \"{uses}\"")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfiguredIgnore {
    pub declared_at: Location,
    pub selector: SuppressionSelector,
    pub location: IgnoreLocation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UnusedConfiguredIgnoreReporting {
    #[default]
    ReportUnusedConfiguredIgnores,
    WithholdBecauseTheAnalysisIsIncomplete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum RemoteFindingVisibility {
    #[default]
    OnlyFindingsThatFailTheRun,
    EveryFinding,
}

pub const REMOTE_FINDING_VISIBILITY_NAMES: &[&str] = &["failing", "all"];

impl RemoteFindingVisibility {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "failing" => Some(Self::OnlyFindingsThatFailTheRun),
            "all" => Some(Self::EveryFinding),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::OnlyFindingsThatFailTheRun => "failing",
            Self::EveryFinding => "all",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SuppressionPolicy {
    pub enablement: RuleEnablement,
    pub configured_ignores: Vec<ConfiguredIgnore>,
    pub permission: SuppressionPermission,
    pub unused_configured_ignores: UnusedConfiguredIgnoreReporting,
    pub repository_root_in_source_names: RepositoryRootInSourceNames,
    pub remote_findings: RemoteFindingVisibility,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RepositoryRootInSourceNames {
    #[default]
    SourceNamesAreRepositoryPaths,
    SourceNamesStartWith(String),
}

impl RepositoryRootInSourceNames {
    fn repository_path<'name>(&self, source_name: &'name str) -> &'name str {
        match self {
            Self::SourceNamesAreRepositoryPaths => source_name,
            Self::SourceNamesStartWith(root) => source_name
                .strip_prefix(root.as_str())
                .and_then(|rest| rest.strip_prefix('/'))
                .unwrap_or(source_name),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SuppressionSource {
    InlineDirective { comment: Location },
    ConfiguredIgnore { declared_at: Location },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuppressedDiagnostic {
    pub diagnostic: Diagnostic,
    pub suppression: SuppressionSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PolicyOutcome {
    pub diagnostics: Vec<Diagnostic>,
    pub suppressed: Vec<SuppressedDiagnostic>,
    pub hidden_remote_findings: usize,
}

struct DirectiveUse<'project> {
    document: &'project ProjectDocument,
    directive: SuppressionDirective,
    matches_per_selector: Vec<usize>,
}

enum Decision {
    Keep(Diagnostic),
    Suppress {
        diagnostic: Diagnostic,
        suppression: SuppressionSource,
    },
}

pub fn apply_policy(
    project: &Project,
    rules: &[RuleDeclaration],
    diagnostics: Vec<Diagnostic>,
    completeness: &Completeness,
    policy: &SuppressionPolicy,
) -> Result<PolicyOutcome, InvalidIdentifier> {
    apply_policy_counting_findings_withheld_from_the_report(
        project,
        rules,
        diagnostics,
        Vec::new(),
        completeness,
        policy,
    )
}

pub fn apply_policy_counting_findings_withheld_from_the_report(
    project: &Project,
    rules: &[RuleDeclaration],
    diagnostics: Vec<Diagnostic>,
    withheld_findings: Vec<Diagnostic>,
    completeness: &Completeness,
    policy: &SuppressionPolicy,
) -> Result<PolicyOutcome, InvalidIdentifier> {
    let identifiers = PolicyIdentifiers::new()?;
    let mut outcome = PolicyOutcome::default();
    let mut directives: Vec<DirectiveUse<'_>> = Vec::new();
    for document in project
        .documents()
        .iter()
        .filter(|document| document.origin() == DocumentOrigin::ProjectFile)
    {
        let found = directives_of(document, rules);
        if project.is_reached_only_through_calls(document.id()) {
            directives.extend(found.directives.into_iter().map(|directive| DirectiveUse {
                document,
                matches_per_selector: vec![0; directive.selectors.len()],
                directive,
            }));
            continue;
        }
        for invalid in found.invalid {
            outcome.diagnostics.push(Diagnostic::new(
                identifiers.inline_suppression.clone(),
                identifiers.invalid_suppression_directive.clone(),
                INVALID_SUPPRESSION_DIRECTIVE.default_severity,
                location_in(document, invalid.defect_span()),
                defect_wording(&invalid.defect),
            ));
        }
        directives.extend(found.directives.into_iter().map(|directive| DirectiveUse {
            document,
            matches_per_selector: vec![0; directive.selectors.len()],
            directive,
        }));
    }
    let mut configured_matches = vec![0_usize; policy.configured_ignores.len()];
    let is_decided = |diagnostic: &Diagnostic| {
        diagnostic.is_decided_by_an_enforced_policy()
            || policy
                .enablement
                .state_of_code(diagnostic.rule(), diagnostic.code())
                .is_enabled()
    };
    for withheld in withheld_findings
        .into_iter()
        .filter(is_decided)
        .filter_map(|withheld| without_what_a_constant_false_condition_skips(project, withheld))
    {
        decide(
            project,
            withheld,
            policy,
            &mut directives,
            &mut configured_matches,
        );
    }
    for diagnostic in diagnostics {
        if !is_decided(&diagnostic) {
            continue;
        }
        let Some(diagnostic) = without_what_a_constant_false_condition_skips(project, diagnostic)
        else {
            continue;
        };
        match decide(
            project,
            diagnostic,
            policy,
            &mut directives,
            &mut configured_matches,
        ) {
            Decision::Keep(diagnostic) => {
                if policy.remote_findings == RemoteFindingVisibility::OnlyFindingsThatFailTheRun
                    && remote_origin(project, &diagnostic).is_some()
                    && diagnostic.github_rejection().is_none()
                    && diagnostic.rule().namespace().is_none()
                {
                    outcome.hidden_remote_findings += 1;
                } else {
                    outcome
                        .diagnostics
                        .push(with_dependency_blocking(project, diagnostic));
                }
            }
            Decision::Suppress {
                diagnostic,
                suppression,
            } => outcome.suppressed.push(SuppressedDiagnostic {
                diagnostic,
                suppression,
            }),
        }
    }
    for directive_use in directives
        .iter()
        .filter(|directive_use| !project.is_reached_only_through_calls(directive_use.document.id()))
    {
        report_directive_use(
            directive_use,
            policy,
            completeness.incomplete_rule_analyses(),
            &identifiers,
            &mut outcome.diagnostics,
        );
    }
    for (ignore, matches) in policy.configured_ignores.iter().zip(&configured_matches) {
        report_configured_ignore(
            ignore,
            *matches,
            policy,
            &identifiers,
            &mut outcome.diagnostics,
        );
    }
    outcome.diagnostics = outcome
        .diagnostics
        .into_iter()
        .filter_map(|diagnostic| {
            if diagnostic.is_decided_by_an_enforced_policy() {
                return Some(diagnostic);
            }
            match policy
                .enablement
                .state_of_code(diagnostic.rule(), diagnostic.code())
            {
                RuleState::Enabled => Some(diagnostic),
                RuleState::EnabledWithSeverity(_) if diagnostic.lifecycle().is_some() => {
                    Some(diagnostic)
                }
                RuleState::EnabledWithSeverity(severity) => {
                    Some(diagnostic.with_severity(severity))
                }
                RuleState::Disabled => None,
            }
        })
        .collect();
    outcome.diagnostics.sort_by(|left, right| {
        (left.origin(), left.rule(), left.code(), left.wording()).cmp(&(
            right.origin(),
            right.rule(),
            right.code(),
            right.wording(),
        ))
    });
    Ok(outcome)
}

fn decide(
    project: &Project,
    diagnostic: Diagnostic,
    policy: &SuppressionPolicy,
    directives: &mut [DirectiveUse<'_>],
    configured_matches: &mut [usize],
) -> Decision {
    if diagnostic.is_decided_by_an_enforced_policy() {
        return Decision::Keep(diagnostic);
    }
    let rule = diagnostic.rule();
    let reported_check = RuleCheck::OneCode {
        rule: rule.clone(),
        code: diagnostic.code().clone(),
    };
    let suppressible = match policy.permission.forbids(&[reported_check]) {
        None | Some(ForbiddenSuppressionReporting::ReportSuppressionAndSuppressFinding) => true,
        Some(
            ForbiddenSuppressionReporting::ReportSuppressionAndKeepFinding
            | ForbiddenSuppressionReporting::KeepFindingWithoutReport,
        ) => false,
    };
    let origin = diagnostic.origin();
    let document = document_of(project, origin);
    let mut suppression = None;
    if let Some(document) = document {
        for comment in matching_directives(document, origin.span, &diagnostic, directives) {
            if suppressible && suppression.is_none() {
                suppression = Some(SuppressionSource::InlineDirective { comment });
            }
        }
    }
    for (ignore, count) in policy
        .configured_ignores
        .iter()
        .zip(configured_matches.iter_mut())
    {
        if !ignore.selector.selects(rule, diagnostic.code())
            || !document.is_some_and(|document| {
                ignore_matches(
                    &ignore.location,
                    document,
                    origin.span,
                    &policy.repository_root_in_source_names,
                )
            })
        {
            continue;
        }
        *count += 1;
        if suppressible && suppression.is_none() {
            suppression = Some(SuppressionSource::ConfiguredIgnore {
                declared_at: ignore.declared_at,
            });
        }
    }
    if let Some(suppression) = suppression {
        return Decision::Suppress {
            diagnostic,
            suppression,
        };
    }
    let call_sites = project.uses_sites();
    let mut suppressed_calls = Vec::new();
    let mut first_suppression = None;
    for call in diagnostic.reported_through() {
        let is_call_site = call_sites.iter().any(|site| {
            site.location.document.source() == call.source && site.location.span == call.span
        });
        let Some(caller) = document_of(project, *call).filter(|_| is_call_site) else {
            continue;
        };
        let comments = matching_directives(caller, call.span, &diagnostic, directives);
        if let Some(comment) = comments.first() {
            suppressed_calls.push(*call);
            first_suppression
                .get_or_insert(SuppressionSource::InlineDirective { comment: *comment });
            continue;
        }
        for (ignore, count) in policy
            .configured_ignores
            .iter()
            .zip(configured_matches.iter_mut())
        {
            if !ignore.selector.selects(rule, diagnostic.code())
                || !ignore_matches(
                    &ignore.location,
                    caller,
                    call.span,
                    &policy.repository_root_in_source_names,
                )
            {
                continue;
            }
            *count += 1;
            if !suppressed_calls.contains(call) {
                suppressed_calls.push(*call);
            }
            first_suppression.get_or_insert(SuppressionSource::ConfiguredIgnore {
                declared_at: ignore.declared_at,
            });
        }
    }
    match first_suppression {
        Some(suppression) if suppressible => {
            if diagnostic
                .reported_through()
                .iter()
                .all(|call| suppressed_calls.contains(call))
            {
                Decision::Suppress {
                    diagnostic,
                    suppression,
                }
            } else {
                Decision::Keep(diagnostic.without_reported_through(&suppressed_calls))
            }
        }
        Some(_) | None => Decision::Keep(diagnostic),
    }
}

fn document_of(project: &Project, location: Location) -> Option<&ProjectDocument> {
    project
        .documents()
        .iter()
        .find(|document| document.source().id() == location.source)
}

fn matching_directives(
    document: &ProjectDocument,
    span: Span,
    diagnostic: &Diagnostic,
    directives: &mut [DirectiveUse<'_>],
) -> Vec<Location> {
    let lines = LineRange {
        first: line_of(document, span.start()),
        last: line_of(document, span.end()),
    };
    let mut comments = Vec::new();
    for directive_use in directives
        .iter_mut()
        .filter(|directive_use| directive_use.document.id() == document.id())
    {
        if !directive_use.directive.lines.overlaps(lines) {
            continue;
        }
        for (index, written) in directive_use.directive.selectors.iter().enumerate() {
            if !written
                .selector
                .selects(diagnostic.rule(), diagnostic.code())
            {
                continue;
            }
            if let Some(count) = directive_use.matches_per_selector.get_mut(index) {
                *count += 1;
            }
            comments.push(location_in(
                directive_use.document,
                directive_use.directive.comment,
            ));
        }
    }
    comments
}

struct EnclosingDeclarations<'project> {
    job: Option<&'project str>,
    step_id: Option<&'project str>,
    step_name: Option<&'project str>,
    uses: Option<&'project str>,
}

fn enclosing_declarations(document: &ProjectDocument, span: Span) -> EnclosingDeclarations<'_> {
    let mut enclosing = EnclosingDeclarations {
        job: None,
        step_id: None,
        step_name: None,
        uses: None,
    };
    let Some(model) = document.model() else {
        return enclosing;
    };
    if let Document::WorkflowFile(workflow) = model {
        let job = workflow
            .jobs
            .iter()
            .flat_map(|jobs| &jobs.jobs)
            .find(|job| job.span.contains_span(span) || job.id.span.contains_span(span));
        if let Some(job) = job {
            enclosing.job = Some(&job.id.value);
            if let JobKind::ReusableWorkflowCall(call) = &job.kind {
                enclosing.uses = call.uses.as_ref().map(|uses| uses.text.value.as_str());
            }
        }
    }
    let step = step_sequences_of(model)
        .into_iter()
        .flat_map(|sequence| steps_in_sequence(sequence.items))
        .find(|step| step.span.contains_span(span));
    if let Some(step) = step {
        enclosing.step_id = step.id.as_ref().map(|id| id.value.as_str());
        enclosing.step_name = step
            .name
            .as_ref()
            .and_then(Templated::literal)
            .map(String::as_str);
        if let StepExecution::UsesAction(uses_step) = &step.execution {
            enclosing.uses = uses_step.uses.as_ref().map(|uses| uses.text.value.as_str());
        }
    }
    enclosing
}

fn ignore_matches(
    location: &IgnoreLocation,
    document: &ProjectDocument,
    span: Span,
    root: &RepositoryRootInSourceNames,
) -> bool {
    if let Some(file) = &location.file
        && !file
            .pattern
            .matches(root.repository_path(document.source().name()))
    {
        return false;
    }
    let enclosing = enclosing_declarations(document, span);
    let job_matches = location
        .job
        .as_deref()
        .is_none_or(|job| enclosing.job == Some(job));
    let step_matches = location
        .step
        .as_deref()
        .is_none_or(|step| enclosing.step_id == Some(step) || enclosing.step_name == Some(step));
    let uses_matches = location
        .uses
        .as_deref()
        .is_none_or(|uses| enclosing.uses == Some(uses));
    job_matches && step_matches && uses_matches
}

fn report_directive_use(
    directive_use: &DirectiveUse<'_>,
    policy: &SuppressionPolicy,
    incomplete_rule_analyses: &[IncompleteRuleAnalysis],
    identifiers: &PolicyIdentifiers,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let location = location_in(directive_use.document, directive_use.directive.comment);
    let unused = |selector: &SuppressionSelector, matches: usize| {
        matches == 0
            && selects_an_enabled_rule(policy, selector)
            && !selected_rule_left_a_location_unchecked_under_directive(
                directive_use,
                selector,
                incomplete_rule_analyses,
            )
    };
    let every_selector_unused = directive_use
        .directive
        .selectors
        .iter()
        .zip(&directive_use.matches_per_selector)
        .all(|(written, matches)| unused(&written.selector, *matches));
    let mut removal = every_selector_unused
        .then(|| directive_removal(directive_use.document, &directive_use.directive))
        .flatten();
    let mut forbidden: Vec<String> = Vec::new();
    for (index, (written, matches)) in directive_use
        .directive
        .selectors
        .iter()
        .zip(&directive_use.matches_per_selector)
        .enumerate()
    {
        let selector = &written.selector;
        match forbidden_reporting(policy, selector) {
            Some(
                ForbiddenSuppressionReporting::ReportSuppressionAndKeepFinding
                | ForbiddenSuppressionReporting::ReportSuppressionAndSuppressFinding,
            ) => forbidden.push(selector.text()),
            Some(ForbiddenSuppressionReporting::KeepFindingWithoutReport) | None => {}
        }
        if unused(selector, *matches) {
            let line_description = match directive_use.directive.placement {
                DirectivePlacement::SameLine => "this line",
                DirectivePlacement::NextLine => "the next line",
            };
            let diagnostic = Diagnostic::new(
                identifiers.unused_suppression.clone(),
                identifiers.unused_suppression_selector.clone(),
                UNUSED_SUPPRESSION_SELECTOR.default_severity,
                location,
                DiagnosticWording::stating(format!(
                    "suppression of {} matches no diagnostic on {line_description}",
                    selector.text()
                ))
                .with_help("remove it"),
            )
            .with_reported_text(UNUSED_SUPPRESSION_SELECTOR.reported_text);
            let fix = if every_selector_unused {
                removal.take()
            } else {
                selector_removal(directive_use.document, &directive_use.directive, index)
            };
            diagnostics.push(match fix {
                Some(fix) => diagnostic.with_fix(fix),
                None => diagnostic,
            });
        }
    }
    if !forbidden.is_empty() {
        diagnostics.push(Diagnostic::new(
            identifiers.forbidden_suppression.clone(),
            identifiers.forbidden_suppression_code.clone(),
            FORBIDDEN_SUPPRESSION.default_severity,
            location,
            DiagnosticWording::stating(format!(
                "the suppression policy forbids suppressing {}",
                forbidden.join(", ")
            ))
            .with_help("fix the finding instead"),
        ));
    }
}

fn selected_rule_left_a_location_unchecked_under_directive(
    directive_use: &DirectiveUse<'_>,
    selector: &SuppressionSelector,
    incomplete_rule_analyses: &[IncompleteRuleAnalysis],
) -> bool {
    let document = directive_use.document;
    let selected_rules = selector.rules();
    incomplete_rule_analyses.iter().any(|analysis| {
        let unchecked = analysis.unchecked_location;
        if unchecked.source != document.source().id() || !selected_rules.contains(&&analysis.rule) {
            return false;
        }
        let region = enclosing_step_or_job(document, unchecked.span);
        directive_use.directive.lines.overlaps(LineRange {
            first: line_of(document, region.start()),
            last: line_of(document, region.end()),
        })
    })
}

fn enclosing_step_or_job(document: &ProjectDocument, span: Span) -> Span {
    let steps = document
        .model()
        .into_iter()
        .flat_map(step_sequences_of)
        .flat_map(|sequence| steps_in_sequence(sequence.items))
        .map(|step| step.span);
    let jobs = document
        .workflow()
        .into_iter()
        .flat_map(|workflow| &workflow.jobs)
        .flat_map(|jobs| &jobs.jobs)
        .map(|job| job.span);
    steps
        .chain(jobs)
        .find(|region| region.contains_span(span))
        .unwrap_or(span)
}

fn directive_removal(document: &ProjectDocument, directive: &SuppressionDirective) -> Option<Fix> {
    let source = document.source();
    let comment = directive.comment;
    let comment_line = line_of(document, comment.start());
    let line = source.line_span(comment_line)?;
    let span = match directive.placement {
        DirectivePlacement::SameLine => {
            let before = source.slice(Span::new(line.start(), comment.start())?)?;
            let kept = before.trim_end_matches([' ', '\t']).len();
            let start = ByteOffset::from_usize(line.start().to_usize() + kept)?;
            Span::new(start, comment.end())?
        }
        DirectivePlacement::NextLine => {
            let end = source
                .line_span(comment_line.saturating_add(1))
                .map_or(source.end_offset(), Span::start);
            Span::new(line.start(), end)?
        }
    };
    Fix::new(
        "Remove the suppression comment",
        FixApplicability::Safe,
        vec![TextEdit {
            location: location_in(document, span),
            replacement: String::new(),
        }],
    )
    .ok()
}

fn selector_removal(
    document: &ProjectDocument,
    directive: &SuppressionDirective,
    removed: usize,
) -> Option<Fix> {
    let source = document.source();
    let mut written: Vec<(Span, bool)> = directive
        .selectors
        .iter()
        .enumerate()
        .flat_map(|(index, selector)| {
            selector
                .written_at
                .iter()
                .map(move |span| (*span, index == removed))
        })
        .collect();
    written.sort_by_key(|(span, _)| span.start());
    let first = written.first()?.0;
    let last = written.last()?.0;
    let removed_text = source.slice(
        directive
            .selectors
            .get(removed)?
            .written_at
            .first()
            .copied()?,
    )?;
    let kept: Vec<(usize, Span)> = written
        .iter()
        .enumerate()
        .filter(|(_, (_, is_removed))| !is_removed)
        .map(|(position, (span, _))| (position, *span))
        .collect();
    let mut replacement = String::new();
    for (kept_position, (position, span)) in kept.iter().enumerate() {
        replacement.push_str(source.slice(*span)?);
        if kept_position + 1 < kept.len() {
            let next = written.get(position + 1)?.0;
            replacement.push_str(source.slice(Span::new(span.end(), next.start())?)?);
        }
    }
    Fix::new(
        format!("Remove \"{removed_text}\" from the suppression comment"),
        FixApplicability::Safe,
        vec![TextEdit {
            location: location_in(document, Span::new(first.start(), last.end())?),
            replacement,
        }],
    )
    .ok()
}

fn report_configured_ignore(
    ignore: &ConfiguredIgnore,
    matches: usize,
    policy: &SuppressionPolicy,
    identifiers: &PolicyIdentifiers,
    diagnostics: &mut Vec<Diagnostic>,
) {
    match forbidden_reporting(policy, &ignore.selector) {
        Some(
            ForbiddenSuppressionReporting::ReportSuppressionAndKeepFinding
            | ForbiddenSuppressionReporting::ReportSuppressionAndSuppressFinding,
        ) => diagnostics.push(Diagnostic::new(
            identifiers.forbidden_suppression.clone(),
            identifiers.forbidden_suppression_code.clone(),
            FORBIDDEN_SUPPRESSION.default_severity,
            ignore.declared_at,
            DiagnosticWording::stating(format!(
                "the suppression policy forbids ignoring {}",
                ignore.selector.text()
            ))
            .with_help("fix the finding instead"),
        )),
        Some(ForbiddenSuppressionReporting::KeepFindingWithoutReport) | None => {}
    }
    // An entry is reported only after a check that covers every file and rule it can select,
    // following the Go configuration documentation.
    //
    // - [`docs/config.md`, lines 595 to 596][unused-entry-report]
    //
    // [unused-entry-report]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L595-L596
    let reportable = policy.unused_configured_ignores
        == UnusedConfiguredIgnoreReporting::ReportUnusedConfiguredIgnores;
    if matches == 0 && reportable && selects_an_enabled_rule(policy, &ignore.selector) {
        diagnostics.push(
            Diagnostic::new(
                identifiers.unused_suppression.clone(),
                identifiers.unused_configured_ignore.clone(),
                UNUSED_CONFIGURED_IGNORE.default_severity,
                ignore.declared_at,
                DiagnosticWording::stating(format!(
                    "ignore of {} for {} matches no diagnostic",
                    ignore.selector.text(),
                    ignore.location.describe()
                ))
                .with_help("remove it"),
            )
            .with_reported_text(UNUSED_CONFIGURED_IGNORE.reported_text),
        );
    }
}

fn selects_an_enabled_rule(policy: &SuppressionPolicy, selector: &SuppressionSelector) -> bool {
    selector.checks().iter().any(|check| match check {
        RuleCheck::WholeRule { rule } => policy.enablement.state_of(rule).is_enabled(),
        RuleCheck::OneCode { rule, code } => {
            policy.enablement.state_of_code(rule, code).is_enabled()
        }
    })
}

fn forbidden_reporting(
    policy: &SuppressionPolicy,
    selector: &SuppressionSelector,
) -> Option<ForbiddenSuppressionReporting> {
    policy.permission.forbids(&selector.checks())
}

fn location_in(document: &ProjectDocument, span: Span) -> Location {
    Location {
        source: document.source().id(),
        span,
    }
}

struct PolicyIdentifiers {
    inline_suppression: RuleId,
    unused_suppression: RuleId,
    forbidden_suppression: RuleId,
    invalid_suppression_directive: DiagnosticCode,
    unused_suppression_selector: DiagnosticCode,
    unused_configured_ignore: DiagnosticCode,
    forbidden_suppression_code: DiagnosticCode,
}

impl PolicyIdentifiers {
    fn new() -> Result<Self, InvalidIdentifier> {
        Ok(Self {
            inline_suppression: RuleId::new(INLINE_SUPPRESSION_RULE)?,
            unused_suppression: RuleId::new(UNUSED_SUPPRESSION_RULE)?,
            forbidden_suppression: RuleId::new(FORBIDDEN_SUPPRESSION_RULE)?,
            invalid_suppression_directive: DiagnosticCode::new(INVALID_SUPPRESSION_DIRECTIVE.name)?,
            unused_suppression_selector: DiagnosticCode::new(UNUSED_SUPPRESSION_SELECTOR.name)?,
            unused_configured_ignore: DiagnosticCode::new(UNUSED_CONFIGURED_IGNORE.name)?,
            forbidden_suppression_code: DiagnosticCode::new(FORBIDDEN_SUPPRESSION.name)?,
        })
    }
}

/// The Go implementation keeps dependency findings visible and lets only errors that guarantee an
/// execution failure fail the check.
///
/// - [`docs/config.md`, lines 285 to 286][findings-in-dependencies]
///
/// [findings-in-dependencies]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L285-L286
fn remote_origin<'project>(
    project: &'project Project,
    diagnostic: &Diagnostic,
) -> Option<&'project ProjectDocument> {
    project
        .documents()
        .iter()
        .find(|document| document.source().id() == diagnostic.origin().source)
        .filter(|document| document.origin() == DocumentOrigin::RemoteRepositoryFile)
}

/// Where GitHub reads the place of a finding that it rejects, or `None` when GitHub accepts the
/// text under the finding.
pub fn evaluation_point_of(project: &Project, diagnostic: &Diagnostic) -> Option<EvaluationPoint> {
    let rejection = diagnostic.github_rejection()?;
    let document = document_of(project, diagnostic.origin())?;
    Some(evaluation_point(
        document,
        diagnostic.origin().span,
        rejection,
    ))
}

/// GitHub skips a step or job whose `if` is constant false, and the run succeeds. A finding that
/// fails such a step or job when it runs never happens, also one that every call reaches only
/// through such a step or job. A finding at workflow load still does.
fn without_what_a_constant_false_condition_skips(
    project: &Project,
    diagnostic: Diagnostic,
) -> Option<Diagnostic> {
    let Some(point) = evaluation_point_of(project, &diagnostic) else {
        return Some(diagnostic);
    };
    let origin_guards = match point {
        EvaluationPoint::WorkflowLoad => return Some(diagnostic),
        EvaluationPoint::ActionLoadAtTheUsingStep => None,
        EvaluationPoint::StepRun => Some(OriginGuards::StepAndJob),
        EvaluationPoint::JobSetUp | EvaluationPoint::StepEnvironmentOrCondition => {
            Some(OriginGuards::JobOnly)
        }
    };
    let Some(document) = document_of(project, diagnostic.origin()) else {
        return Some(diagnostic);
    };
    let skipped = |chain: CallChainOutcome| {
        let outcome = match origin_guards {
            Some(guards) => outcome_through_the_origin_step(
                project,
                chain,
                document.id(),
                diagnostic.origin(),
                guards,
            ),
            None => chain,
        };
        outcome == CallChainOutcome::CallSkippedByConstantCondition
    };
    if skipped(CallChainOutcome::EveryCallInTheChainRuns) {
        return None;
    }
    let skipped_calls: Vec<Location> = diagnostic
        .reported_through()
        .iter()
        .copied()
        .filter(|call| {
            call_chain_outcome(project, *call, document.id(), point).is_some_and(skipped)
        })
        .collect();
    if !skipped_calls.is_empty() && skipped_calls.len() == diagnostic.reported_through().len() {
        return None;
    }
    Some(diagnostic.without_reported_through(&skipped_calls))
}

fn with_dependency_blocking(project: &Project, diagnostic: Diagnostic) -> Diagnostic {
    let Some(origin) = remote_origin(project, &diagnostic) else {
        return diagnostic;
    };
    let Some(point) = evaluation_point_of(project, &diagnostic) else {
        return diagnostic.with_blocking(Blocking::ReportedWithoutBlocking);
    };
    let established = diagnostic.reported_through().iter().any(|call| {
        call_chain_outcome(project, *call, origin.id(), point)
            .map(|outcome| {
                let guards = match point {
                    EvaluationPoint::WorkflowLoad | EvaluationPoint::ActionLoadAtTheUsingStep => {
                        return outcome;
                    }
                    EvaluationPoint::JobSetUp | EvaluationPoint::StepEnvironmentOrCondition => {
                        OriginGuards::JobOnly
                    }
                    EvaluationPoint::StepRun => OriginGuards::StepAndJob,
                };
                outcome_through_the_origin_step(
                    project,
                    outcome,
                    origin.id(),
                    diagnostic.origin(),
                    guards,
                )
            })
            .is_some_and(|outcome| caller_establishes_the_failure(point, outcome))
    });
    if established {
        diagnostic
    } else {
        diagnostic.with_blocking(Blocking::ReportedWithoutBlocking)
    }
}

fn defect_wording(defect: &DirectiveDefect) -> DiagnosticWording {
    match defect {
        DirectiveDefect::EmptyReason => {
            DiagnosticWording::stating("suppression has \" -- \" and no reason after it")
                .with_help("write the reason or remove \" --\"")
        }
        DirectiveDefect::UnclosedBracket => {
            DiagnosticWording::stating("suppression \"ignore[\" has no closing \"]\"")
                .with_help("write ignore[RULE ...]")
        }
        DirectiveDefect::TextAfterBracket { text, .. } => {
            DiagnosticWording::stating(format!("suppression has \"{text}\" after \"]\""))
                .with_help("put a reason after \" -- \"")
        }
        DirectiveDefect::UnknownCommand { command } => {
            DiagnosticWording::stating(format!("\"{command}\" is not a suppression directive"))
                .with_help("write ignore RULE, ignore[RULE ...] or ignore-next-line RULE")
        }
        DirectiveDefect::SameLineFormAloneOnLine { command } => DiagnosticWording::stating(format!(
            "\"{command}\" suppresses diagnostics on its own line, and this comment is alone on its line"
        ))
        .with_help(format!("use {command}-next-line before the declaration")),
        DirectiveDefect::NextLineFormAfterContent { command } => DiagnosticWording::stating(format!(
            "\"{command}\" suppresses the next line, so it must be alone on the line before the declaration"
        )),
        DirectiveDefect::NextLineFormBeforeNoDeclaration { command } => {
            DiagnosticWording::stating(format!(
                "\"{command}\" is followed by a blank line or a comment, so it suppresses nothing"
            ))
            .with_help("put it directly before the declaration")
        }
        DirectiveDefect::NoSelector => DiagnosticWording::stating("suppression names no rule")
            .with_help("name at least one rule, separated by commas or spaces"),
        DirectiveDefect::UnknownRule { name, closest } => {
            let statement =
                DiagnosticWording::stating(format!("suppression names the unknown rule \"{name}\""));
            match closest {
                Some(closest) => statement.with_help(format!("write \"{closest}\" instead")),
                None => statement,
            }
        }
        DirectiveDefect::UnknownCode { rule, code } => {
            DiagnosticWording::stating(format!("rule \"{rule}\" has no diagnostic code \"{code}\""))
        }
    }
}
