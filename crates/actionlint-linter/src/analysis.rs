use std::collections::BTreeSet;
use std::collections::HashSet;

use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DistinctValues;
use actionlint_diagnostics::GithubRejection;
use actionlint_diagnostics::IncompleteRuleAnalysis;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::UnevaluatedPlace;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_semantic::ActionDeclaration;
use actionlint_semantic::DocumentId;
use actionlint_semantic::DocumentOrigin;
use actionlint_semantic::InvocationKind;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectCallGraph;
use actionlint_semantic::ProjectDocument;
use actionlint_semantic::ReferenceUnavailability;
use actionlint_semantic::UnavailableReference;
use actionlint_semantic::UsesResolution;
use actionlint_semantic::UsesSite;
use actionlint_semantic::UsesSiteId;
use actionlint_semantic::calls_at;
use actionlint_semantic::cancellation::CancellationCheckpoint;
use actionlint_semantic::cancellation::UncancellableAnalysis;
use actionlint_semantic::expressions::CallGraphAndTypedExpressions;
use actionlint_semantic::expressions::TypedProjectExpressions;
use actionlint_semantic::expressions::unavailable_references_behind_output_reads;

use crate::completion::document_of;
use crate::interface::Subject;
use crate::interface::UnevaluatedRulePlace;
use crate::report::AnalysisReport;
use crate::runner::ReaderViewOfAFinding;
use crate::runner::RuleSet;
use crate::subjects::Condition;
use crate::subjects::Expression;

pub fn analyze(project: &Project, rules: &RuleSet) -> AnalysisReport {
    match analyze_until_cancelled(project, rules, &UncancellableAnalysis) {
        Ok(report) => report,
        Err(never) => match never {},
    }
}

pub fn analyze_until_cancelled<C: CancellationCheckpoint>(
    project: &Project,
    rules: &RuleSet,
    cancellation: &C,
) -> Result<AnalysisReport, C::Cancelled> {
    cancellation.stop_when_requested()?;
    let graph_and_expressions = CallGraphAndTypedExpressions::new(project);
    cancellation.stop_when_requested()?;
    let run = rules.run_until_cancelled(&graph_and_expressions, cancellation)?;
    let mut incomplete_rule_analyses = run.incomplete_rule_analyses;
    incomplete_rule_analyses.extend(incomplete_expression_rule_analyses(
        graph_and_expressions.expressions(),
        project,
        rules,
    ));
    let findings =
        split_off_called_workflow_findings(project, rules, cancellation, run.diagnostics)?;
    let with_calls = |findings: Vec<Diagnostic>| {
        let mut findings: Vec<Diagnostic> = findings
            .into_iter()
            .map(|diagnostic| {
                with_calls_into_dependency(graph_and_expressions.call_graph(), diagnostic)
            })
            .collect();
        sort_diagnostics(&mut findings);
        findings
    };
    let diagnostics = with_calls(findings.reported);
    let withheld = with_calls(findings.withheld_until_the_called_workflow_is_checked);
    let origins_of_errors: DistinctValues<Location> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity() == Severity::Error)
        .map(Diagnostic::origin)
        .collect();
    let unavailability_notes = project
        .unavailable_references()
        .iter()
        .filter(|unavailable| {
            !has_error_at(project, &origins_of_errors, unavailable.site)
        })
        .map(|unavailable| {
            located_reason(
                project,
                unavailability_reason(unavailable),
                unavailable.site,
            )
        })
        .chain(unparsed_dependency_reasons(project))
        .chain(
            project
                .cached_answers_after_refetch_failure()
                .map(|cached_answer| {
                    located_reason(
                        project,
                        format!(
                            "\"{}\" was refetched online and failed ({}), so the check read the cached answer",
                            cached_answer.remote, cached_answer.refetch_failure
                        ),
                        cached_answer.site,
                    )
                }),
        );
    let completeness = project
        .documents()
        .iter()
        .filter(|document| document.origin() == DocumentOrigin::ProjectFile)
        .map(|document| document.problems().completeness.clone())
        .chain(unavailability_notes)
        .fold(Completeness::complete(), Completeness::combined_with);
    let completeness = incomplete_rule_analyses
        .into_iter()
        .fold(completeness, Completeness::with_incomplete_rule_analysis);
    let completeness = unevaluated_places_of_rules(project, &run.unevaluated_places)
        .into_iter()
        .fold(completeness, Completeness::with_unevaluated_place);
    let mut report = AnalysisReport::new(completeness)
        .with_diagnostics(diagnostics)
        .with_rule_defects(run.defects);
    report.findings_withheld_until_the_called_workflow_is_checked = withheld;
    Ok(report)
}

struct FindingsByReportingCheck {
    reported: Vec<Diagnostic>,
    withheld_until_the_called_workflow_is_checked: Vec<Diagnostic>,
}

/// A workflow file that only a call reaches reports its own findings when its file is checked.
/// At the caller it reports the findings that the call causes, such as an operation that the
/// cache mode of the caller forbids, and those that keep GitHub from loading the caller.
fn split_off_called_workflow_findings<C: CancellationCheckpoint>(
    project: &Project,
    rules: &RuleSet,
    cancellation: &C,
    diagnostics: Vec<Diagnostic>,
) -> Result<FindingsByReportingCheck, C::Cancelled> {
    let called_workflows = project.workflows_reached_only_through_calls();
    if called_workflows.is_empty() {
        return Ok(FindingsByReportingCheck {
            reported: diagnostics,
            withheld_until_the_called_workflow_is_checked: Vec::new(),
        });
    }
    let sources_of_called_workflows: HashSet<SourceId> = called_workflows
        .iter()
        .map(|workflow| workflow.source())
        .collect();
    let checked_alone = CallGraphAndTypedExpressions::with_workflows_checked_alone(
        project,
        called_workflows.clone(),
    );
    let reported_when_checked_alone: Vec<Diagnostic> = rules
        .run_until_cancelled(&checked_alone, cancellation)?
        .diagnostics
        .into_iter()
        .filter(|diagnostic| sources_of_called_workflows.contains(&diagnostic.origin().source))
        .collect();
    let views_when_checked_alone: DistinctValues<ReaderViewOfAFinding<'_>> =
        reported_when_checked_alone
            .iter()
            .map(ReaderViewOfAFinding::of)
            .collect();
    let (withheld, reported) = diagnostics.into_iter().partition(|diagnostic| {
        diagnostic.github_rejection() != Some(GithubRejection::Load)
            && views_when_checked_alone.contains(&ReaderViewOfAFinding::of(diagnostic))
    });
    Ok(FindingsByReportingCheck {
        reported,
        withheld_until_the_called_workflow_is_checked: withheld,
    })
}

fn incomplete_expression_rule_analyses(
    expressions: &TypedProjectExpressions<'_>,
    project: &Project,
    rules: &RuleSet,
) -> Vec<IncompleteRuleAnalysis> {
    let expression_rules: Vec<RuleId> = rules
        .declarations()
        .into_iter()
        .filter(|declaration| [Expression::NAME, Condition::NAME].contains(&declaration.subject()))
        .map(|declaration| declaration.id().clone())
        .collect();
    let mut analyses = Vec::new();
    for occurrence in expressions.expression_occurrences() {
        if unavailable_references_behind_output_reads(project, occurrence).is_empty() {
            continue;
        }
        let unchecked_location = Location {
            source: occurrence.document.source().id(),
            span: occurrence.expression.delimited_span,
        };
        analyses.extend(expression_rules.iter().map(|rule| IncompleteRuleAnalysis {
            rule: rule.clone(),
            unchecked_location,
        }));
    }
    analyses
}

pub fn sort_diagnostics(diagnostics: &mut [Diagnostic]) {
    diagnostics.sort_by(compare_diagnostics);
}

pub(crate) fn compare_diagnostics(left: &Diagnostic, right: &Diagnostic) -> std::cmp::Ordering {
    (left.origin(), left.rule(), left.code(), left.wording()).cmp(&(
        right.origin(),
        right.rule(),
        right.code(),
        right.wording(),
    ))
}

/// A finding in an action names the calls from the job that holds the first step on. When that job
/// is in a workflow of another repository, the calls of that workflow come before them. A finding
/// that names no call holds for every call of its file.
fn with_calls_into_dependency(
    call_graph: &ProjectCallGraph<'_>,
    diagnostic: Diagnostic,
) -> Diagnostic {
    let project = call_graph.project();
    let Some(dependency) = project
        .documents()
        .iter()
        .find(|document| document.source().id() == diagnostic.origin().source)
        .filter(|document| {
            document.origin() == DocumentOrigin::RemoteRepositoryFile
                || project.is_reached_only_through_calls(document.id())
        })
    else {
        return diagnostic;
    };
    let calls_that_the_finding_names: Vec<UsesSite<'_>> = diagnostic
        .reported_through()
        .iter()
        .filter(|call| call.source != dependency.source().id())
        .flat_map(|call| calls_at(project, *call))
        .collect();
    let mut files_without_their_callers: BTreeSet<DocumentId> = calls_that_the_finding_names
        .iter()
        .filter(|call| call.id.invocation == InvocationKind::StepCallsAction)
        .filter_map(|call| project.document(call.id.document))
        .filter(|document| {
            document.origin() == DocumentOrigin::RemoteRepositoryFile
                && document.workflow().is_some()
        })
        .map(ProjectDocument::id)
        .collect();
    let names_a_place_in_the_project = diagnostic.reported_through().iter().any(|place| {
        document_of(project, *place)
            .is_some_and(|document| document.origin() == DocumentOrigin::ProjectFile)
    });
    if files_without_their_callers.is_empty() && !names_a_place_in_the_project {
        files_without_their_callers.insert(dependency.id());
    }
    if diagnostic.github_rejection() == Some(GithubRejection::Load) {
        files_without_their_callers.extend(callers_reached_only_through_calls(
            call_graph,
            dependency.id(),
        ));
    }
    let reported_through: DistinctValues<Location> =
        diagnostic.reported_through().iter().copied().collect();
    let calls: BTreeSet<Location> = files_without_their_callers
        .into_iter()
        .flat_map(|file| call_graph.calls_from_project_files_reaching(file))
        .map(|call| Location {
            source: call.document.source(),
            span: call.span,
        })
        .filter(|call| !reported_through.contains(call))
        .collect();
    calls
        .into_iter()
        .fold(diagnostic, Diagnostic::with_reported_through)
}

/// The files between a file and the workflows that the check names, for a rejection that stops each
/// of them from starting.
fn callers_reached_only_through_calls(
    call_graph: &ProjectCallGraph<'_>,
    file: DocumentId,
) -> BTreeSet<DocumentId> {
    let project = call_graph.project();
    let mut callers = BTreeSet::new();
    let mut pending = vec![file];
    while let Some(called) = pending.pop() {
        for call in call_graph.calls_from_project_files_reaching(called) {
            if project.is_reached_only_through_calls(call.document) && callers.insert(call.document)
            {
                pending.push(call.document);
            }
        }
    }
    callers
}

/// An error at a `uses` reference says that GitHub fails there, so the note that the reference
/// was not checked tells the reader nothing more.
fn has_error_at(
    project: &Project,
    origins_of_errors: &DistinctValues<Location>,
    site: UsesSiteId,
) -> bool {
    project.uses_site(site).is_some_and(|site| {
        let source = site.location.document.source();
        let has_error = |span| origins_of_errors.contains(&Location { source, span });
        has_error(site.location.span)
            || project
                .source(source)
                .and_then(|text| site.specification.written_ref_span(text))
                .is_some_and(has_error)
    })
}

fn located_reason(project: &Project, reason: String, site: UsesSiteId) -> Completeness {
    match project.uses_site(site) {
        Some(site) => Completeness::incomplete_at(
            reason,
            Location {
                source: site.location.document.source(),
                span: site.location.span,
            },
        ),
        None => Completeness::incomplete(reason),
    }
}

fn unparsed_dependency_reasons(project: &Project) -> Vec<Completeness> {
    let unparsed: BTreeSet<DocumentId> = project
        .documents()
        .iter()
        .filter(|document| {
            document.origin() == DocumentOrigin::RemoteRepositoryFile
                && (document.model().is_none() || !document.problems().completeness.is_complete())
        })
        .map(ProjectDocument::id)
        .collect();
    project
        .uses_sites()
        .into_iter()
        .filter(|site| {
            let callee = match project.uses_resolution(site.id) {
                Some(UsesResolution::ReusableWorkflow(workflow)) => Some(workflow),
                Some(UsesResolution::Action(action)) => {
                    match project.action(action).map(|action| &action.declaration) {
                        Some(ActionDeclaration::ManifestFile { manifest }) => Some(*manifest),
                        Some(
                            ActionDeclaration::DockerfileWithoutManifest { .. }
                            | ActionDeclaration::ContainerImageInUses { .. },
                        )
                        | None => None,
                    }
                }
                Some(
                    UsesResolution::LocalWorkflowFileMissing
                    | UsesResolution::DependsOnCallerCheckout,
                )
                | None => None,
            };
            callee.is_some_and(|callee| unparsed.contains(&callee))
        })
        .map(|site| {
            Completeness::incomplete_at(
                format!(
                    "\"{}\": not checked (fails to parse)",
                    site.specification.text.value
                ),
                Location {
                    source: site.location.document.source(),
                    span: site.location.span,
                },
            )
        })
        .collect()
}

fn unevaluated_places_of_rules(
    project: &Project,
    skipped: &[UnevaluatedRulePlace],
) -> Vec<UnevaluatedPlace> {
    skipped
        .iter()
        .filter_map(|skipped| {
            let document = project
                .documents()
                .iter()
                .find(|document| document.source().id() == skipped.location.source)?;
            match document.origin() {
                DocumentOrigin::ProjectFile => Some(UnevaluatedPlace {
                    rule: skipped.rule.clone(),
                    explanation: skipped.explanation.clone(),
                    document: document.source().name().to_owned(),
                    location: skipped.location,
                }),
                DocumentOrigin::RemoteRepositoryFile => None,
            }
        })
        .collect()
}

pub fn unavailability_reason(unavailable: &UnavailableReference) -> String {
    let reference = &unavailable.reference;
    match &unavailable.reason {
        ReferenceUnavailability::LocalActionMissing => {
            format!("\"{reference}\": not checked (no local action in this directory)")
        }
        ReferenceUnavailability::RevisionNotFound => {
            format!("\"{reference}\": not checked (revision not found)")
        }
        ReferenceUnavailability::ActionFilesMissing => {
            format!(
                "\"{reference}\": not checked (no action manifest or Dockerfile at this revision)"
            )
        }
        ReferenceUnavailability::WorkflowFileMissing => {
            format!("\"{reference}\": not checked (no workflow file at this revision)")
        }
        ReferenceUnavailability::PinnedCommitOrFileMissing => {
            format!("\"{reference}\": not checked (pinned commit or file not found)")
        }
        ReferenceUnavailability::StaleWhileOffline => {
            format!("\"{reference}\": not checked (offline, cached answer expired)")
        }
        ReferenceUnavailability::RepositoryMissingOrInaccessible => {
            format!("\"{reference}\": not checked (repository missing or inaccessible)")
        }
        ReferenceUnavailability::OutsideSuppliedFiles => {
            format!("\"{reference}\": not checked (outside the supplied files)")
        }
        ReferenceUnavailability::NotCachedWhileOffline => {
            format!("\"{reference}\": not checked (offline, not cached)")
        }
        ReferenceUnavailability::RetrievalFailed { detail } => {
            format!("\"{reference}\": not checked (retrieval failed: {detail})")
        }
        ReferenceUnavailability::LocalFileUnreadable { detail } => {
            format!("\"{reference}\": not checked (unreadable: {detail})")
        }
        ReferenceUnavailability::LocalDirectoryMatchesOnlyWithoutCase {
            directory_in_repository,
        } => format!(
            "\"{reference}\": not checked (the repository spells it \"{directory_in_repository}\")"
        ),
        ReferenceUnavailability::HostNotSupported => {
            format!("\"{reference}\": not checked (not on github.com)")
        }
        ReferenceUnavailability::PathLeavesTheRepository => {
            format!("\"{reference}\": not checked (path leaves the repository)")
        }
    }
}
