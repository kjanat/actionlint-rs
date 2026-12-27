mod annotations;
mod check_summary;
mod counts;
mod found_inside;
mod grouping;
mod json_lines_report;
mod json_report;
mod line_reports;
mod pretty_report;
mod report_format_names;
mod sarif_report;
mod streaming;

use actionlint::report_rendering::ProjectAnalysis;
use actionlint::report_rendering::ReportFormat;
use actionlint::report_rendering::ReportOptions;
use actionlint::report_rendering::TerminalColors;
use actionlint::report_rendering::render_report;
use actionlint_diagnostics::Completeness;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::DiagnosticCode;
use actionlint_diagnostics::DiagnosticWording;
use actionlint_diagnostics::LifecyclePolicyEnforcement;
use actionlint_diagnostics::LifecyclePolicyReport;
use actionlint_diagnostics::LifecycleReport;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::Span;
use actionlint_linter::report::CheckReport;
use actionlint_linter::report::Finding;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectBuilder;

const TOOL_VERSION_IN_THESE_TESTS: &str = "9.8.7";

struct SourceFileInAProject {
    source: SourceId,
    text: String,
}

impl SourceFileInAProject {
    fn added_to(builder: &mut ProjectBuilder, name: &str, text: &str) -> Self {
        Self {
            source: builder.add_source(name, text).unwrap(),
            text: text.to_owned(),
        }
    }

    fn location_of(&self, text_before: &str, text_under_the_span: &str) -> Location {
        let searched = format!("{text_before}{text_under_the_span}");
        let Some(found) = self.text.find(&searched) else {
            panic!("{searched:?} does not occur in {:?}", self.text)
        };
        let start = found + text_before.len();
        let end = start + text_under_the_span.len();
        Location {
            source: self.source,
            span: Span::new(
                ByteOffset::from_usize(start).unwrap(),
                ByteOffset::from_usize(end).unwrap(),
            )
            .unwrap(),
        }
    }
}

struct ProjectWithOneSourceFile {
    project: Project,
    file: SourceFileInAProject,
}

impl ProjectWithOneSourceFile {
    fn named(name: &str, text: &str) -> Self {
        let mut builder = ProjectBuilder::new();
        let file = SourceFileInAProject::added_to(&mut builder, name, text);
        Self {
            project: builder.build(),
            file,
        }
    }

    fn location_of(&self, text_before: &str, text_under_the_span: &str) -> Location {
        self.file.location_of(text_before, text_under_the_span)
    }
}

fn location_in_a_source_no_project_holds(source_index: u32) -> Location {
    Location {
        source: SourceId::new(source_index),
        span: Span::new(ByteOffset::new(0), ByteOffset::new(1)).unwrap(),
    }
}

fn location_inside_first_character_of(source: SourceId) -> Location {
    Location {
        source,
        span: Span::new(ByteOffset::new(1), ByteOffset::new(2)).unwrap(),
    }
}

fn finding_of_rule(
    rule: &str,
    severity: Severity,
    code: &str,
    at: Location,
    wording: impl Into<DiagnosticWording>,
) -> Diagnostic {
    Diagnostic::new(
        RuleId::new(rule).unwrap(),
        DiagnosticCode::new(code).unwrap(),
        severity,
        at,
        wording,
    )
}

fn finding(
    severity: Severity,
    code: &str,
    at: Location,
    wording: impl Into<DiagnosticWording>,
) -> Diagnostic {
    finding_of_rule("sample-rule", severity, code, at, wording)
}

fn sample_error(at: Location, wording: impl Into<DiagnosticWording>) -> Diagnostic {
    finding(Severity::Error, "sample-error", at, wording)
}

/// The report follows `TestLifecycleOutput` of the Go implementation.
///
/// - [`lifecycle_test.go`, lines 16 to 26][go-report]
///
/// [go-report]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/output/lifecycle_test.go#L16-L26
fn retiring_runner_lifecycle() -> LifecycleReport {
    let policy =
        |id: &str, description: &str, origin: &str, severity, starts_on: &str, enforcement| {
            LifecyclePolicyReport {
                id: id.to_owned(),
                description: description.to_owned(),
                origin: origin.to_owned(),
                severity,
                starts_on: starts_on.to_owned(),
                enforcement,
            }
        };
    LifecycleReport {
        subject: "runners".to_owned(),
        name: "ubuntu-22.04".to_owned(),
        event: "support-ends".to_owned(),
        source: "https://example.com/notice".to_owned(),
        announced_on: Some("2026-01-01".to_owned()),
        effective_on: Some("2026-12-01".to_owned()),
        as_of: "2026-11-15".to_owned(),
        policies: vec![
            policy(
                "retirement-warning",
                "Warn before retirement",
                "project",
                Severity::Warning,
                "2026-09-01",
                LifecyclePolicyEnforcement::Optional,
            ),
            policy(
                "retirement-required",
                "Require migration",
                "organization",
                Severity::Error,
                "2026-11-01",
                LifecyclePolicyEnforcement::Required,
            ),
        ],
    }
}

trait ReportFixture {
    fn into_finding(self) -> Finding;
}

impl ReportFixture for Diagnostic {
    fn into_finding(self) -> Finding {
        Finding::project(self)
    }
}

impl ReportFixture for Finding {
    fn into_finding(self) -> Finding {
        self
    }
}

fn complete_report_of(diagnostics: Vec<impl crate::ReportFixture>) -> CheckReport {
    CheckReport::new(Completeness::complete()).with_diagnostics(
        diagnostics
            .into_iter()
            .map(ReportFixture::into_finding)
            .collect(),
    )
}

fn report_options() -> ReportOptions<'static> {
    ReportOptions {
        colors: TerminalColors::Disabled,
        tool_version: TOOL_VERSION_IN_THESE_TESTS,
        hidden_remote_findings: 0,
    }
}

fn rendered_projects(format: ReportFormat, projects: &[ProjectAnalysis<'_>]) -> String {
    render_report(format, projects, report_options()).unwrap()
}

fn rendered_report(format: ReportFormat, project: &Project, analysis: &CheckReport) -> String {
    rendered_projects(format, &[ProjectAnalysis { project, analysis }])
}

fn rendered_findings(
    format: ReportFormat,
    project: &Project,
    findings: Vec<impl crate::ReportFixture>,
) -> String {
    rendered_report(format, project, &complete_report_of(findings))
}
