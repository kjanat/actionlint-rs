use std::cell::OnceCell;

use actionlint_diagnostic::{
    Completeness, Diagnostic, DiagnosticCode, DiagnosticWording, Fix, FixApplicability,
    IncompleteRuleAnalysis, InvalidIdentifier, Location, RuleId, Severity, TextEdit,
};
use actionlint_glob_matching::{
    FilterPattern, FilterPatternKind, FilterPatternProblems, parse_filter_pattern,
};
use actionlint_project_model::{DocumentOrigin, Project, ProjectDocument};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_documents::model::{
    Document, JobKind, StepExecution, Templated, step_sequences_of, steps_in_sequence,
};

use crate::finding_completion::{
    RemoteFindingVisibility, document_of, remote_origin, with_dependency_blocking,
    without_what_a_constant_false_condition_skips,
};
use crate::findings_on_the_calling_line::{
    calls_that_decide_the_suppression, finding_on_each_calling_line,
    joined_with_findings_on_calling_lines,
};
use crate::legacy_rule_names::LegacyRuleNames;
use crate::project_analysis::sort_diagnostics;
use crate::rule_declarations::{DeclaredCode, InvalidRuleDeclaration, RuleDeclaration};
use crate::rule_enablement::{RuleEnablement, RuleState};
use crate::rule_interface::RuleCode;
use crate::rule_selectors::{RuleCheck, SuppressionSelector};
use crate::suppression::directives::{
    DirectiveDefect, DirectivePlacement, LineRange, SuppressionDirective, directives_of, line_of,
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
    legacy_rule_names: LegacyRuleNames,
    diagnostics: Vec<Diagnostic>,
    completeness: &Completeness,
    policy: &SuppressionPolicy,
) -> Result<PolicyOutcome, InvalidIdentifier> {
    apply_policy_counting_findings_withheld_from_the_report(
        project,
        rules,
        legacy_rule_names,
        diagnostics,
        Vec::new(),
        completeness,
        policy,
    )
}

pub fn apply_policy_counting_findings_withheld_from_the_report(
    project: &Project,
    rules: &[RuleDeclaration],
    legacy_rule_names: LegacyRuleNames,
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
        let found = directives_of(document, rules, legacy_rule_names);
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
        decide_with_the_finding_of_each_place(
            project,
            withheld,
            policy,
            &mut directives,
            &mut configured_matches,
        );
    }
    let mut on_calling_lines = Vec::new();
    for diagnostic in diagnostics {
        if !is_decided(&diagnostic) {
            continue;
        }
        let Some(diagnostic) = without_what_a_constant_false_condition_skips(project, diagnostic)
        else {
            continue;
        };
        for decision in decide_with_the_finding_of_each_place(
            project,
            diagnostic,
            policy,
            &mut directives,
            &mut configured_matches,
        ) {
            match decision {
                Decision::Keep(diagnostic) => {
                    if let Some(findings) =
                        finding_on_each_calling_line(project, rules, &diagnostic)
                    {
                        on_calling_lines.extend(findings);
                    } else if policy.remote_findings
                        == RemoteFindingVisibility::OnlyFindingsThatFailTheRun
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
    }
    outcome.diagnostics =
        joined_with_findings_on_calling_lines(project, outcome.diagnostics, on_calling_lines);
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
    sort_diagnostics(&mut outcome.diagnostics);
    Ok(outcome)
}

/// A finding that stands for one at each of several places splits when a suppression covers one of
/// those places. A suppression of the finding itself covers every place.
fn decide_with_the_finding_of_each_place(
    project: &Project,
    diagnostic: Diagnostic,
    policy: &SuppressionPolicy,
    directives: &mut [DirectiveUse<'_>],
    configured_matches: &mut [usize],
) -> Vec<Decision> {
    let places = diagnostic.finding_of_each_place().to_vec();
    let decision = decide(project, diagnostic, policy, directives, configured_matches);
    let decision_of_each_place: Vec<Decision> = places
        .into_iter()
        .map(|place| decide(project, place, policy, directives, configured_matches))
        .collect();
    let a_place_is_suppressed = decision_of_each_place
        .iter()
        .any(|decision| matches!(decision, Decision::Suppress { .. }));
    match decision {
        Decision::Keep(_) if a_place_is_suppressed => decision_of_each_place,
        Decision::Keep(_) | Decision::Suppress { .. } => vec![decision],
    }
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
    let place = document.map(|document| PlaceInDocument::new(document, origin.span));
    for (ignore, count) in policy
        .configured_ignores
        .iter()
        .zip(configured_matches.iter_mut())
    {
        if !ignore.selector.selects(rule, diagnostic.code())
            || !place.as_ref().is_some_and(|place| {
                ignore_matches(
                    &ignore.location,
                    place,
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
            site.location.document.source() == call.source
                && site.specification.occurrence_span() == call.span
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
        let place = PlaceInDocument::new(caller, call.span);
        for (ignore, count) in policy
            .configured_ignores
            .iter()
            .zip(configured_matches.iter_mut())
        {
            if !ignore.selector.selects(rule, diagnostic.code())
                || !ignore_matches(
                    &ignore.location,
                    &place,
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
            if calls_that_decide_the_suppression(project, &diagnostic)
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

/// One place of a file, with the job and the step around it.
struct PlaceInDocument<'project> {
    document: &'project ProjectDocument,
    span: Span,
    enclosing: OnceCell<EnclosingDeclarations<'project>>,
}

impl<'project> PlaceInDocument<'project> {
    fn new(document: &'project ProjectDocument, span: Span) -> Self {
        Self {
            document,
            span,
            enclosing: OnceCell::new(),
        }
    }

    fn enclosing_declarations(&self) -> &EnclosingDeclarations<'project> {
        self.enclosing
            .get_or_init(|| enclosing_declarations(self.document, self.span))
    }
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
    place: &PlaceInDocument<'_>,
    root: &RepositoryRootInSourceNames,
) -> bool {
    if let Some(file) = &location.file
        && !file
            .pattern
            .matches(root.repository_path(place.document.source().name()))
    {
        return false;
    }
    let enclosing = place.enclosing_declarations();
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
