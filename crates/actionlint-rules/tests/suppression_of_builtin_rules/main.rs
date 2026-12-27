mod enforced_lifecycle_findings;
mod go_selectors;
mod missing_permissions_of_one_job;

use actionlint_analysis::rule_selectors::SuppressionSelector;
use actionlint_analysis::suppression::ConfiguredIgnore;
use actionlint_analysis::suppression::IgnoreLocation;
use actionlint_analysis::suppression::PolicyOutcome;
use actionlint_analysis::suppression::SuppressionSource;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::formatdoc;

const CLEAN_JOB: &str = concat!(
    "    runs-on: ubuntu-latest\n",
    "    steps:\n",
    "      - run: echo\n",
);

fn workflow_project(text: &str) -> Project {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            formatdoc!(
                r#"
                {}
                permissions: {{}}
            "#,
                text.trim_end_matches('\n')
            ),
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder.build()
}

fn manifest_project(text: &str) -> Project {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "action.yml",
            text,
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    builder.build()
}

fn finding(project: &Project, diagnostic: &Diagnostic) -> (String, String, String) {
    let source = project.source(diagnostic.origin().source).unwrap();
    (
        diagnostic.rule().to_string(),
        diagnostic.code().to_string(),
        source.slice(diagnostic.origin().span).unwrap().to_owned(),
    )
}

fn of_rules<'diagnostic>(
    diagnostics: impl IntoIterator<Item = &'diagnostic Diagnostic>,
    rules: &[&str],
) -> impl Iterator<Item = &'diagnostic Diagnostic> {
    let rules: Vec<String> = rules.iter().map(|rule| (*rule).to_owned()).collect();
    diagnostics
        .into_iter()
        .filter(move |diagnostic| rules.iter().any(|rule| rule == diagnostic.rule().as_str()))
}

fn reported(
    project: &Project,
    outcome: &PolicyOutcome,
    rules: &[&str],
) -> Vec<(String, String, String)> {
    of_rules(&outcome.diagnostics, rules)
        .map(|diagnostic| finding(project, diagnostic))
        .collect()
}

fn suppressed(
    project: &Project,
    outcome: &PolicyOutcome,
    rules: &[&str],
) -> Vec<((String, String, String), &'static str)> {
    outcome
        .suppressed
        .iter()
        .filter(|suppressed| {
            rules
                .iter()
                .any(|rule| *rule == suppressed.diagnostic.rule().as_str())
        })
        .map(|suppressed| {
            let source = match suppressed.suppression {
                SuppressionSource::InlineDirective { .. } => "inline directive",
                SuppressionSource::ConfiguredIgnore { .. } => "configured ignore",
            };
            (finding(project, &suppressed.diagnostic), source)
        })
        .collect()
}

fn triple(rule: &str, code: &str, text: &str) -> (String, String, String) {
    (rule.to_owned(), code.to_owned(), text.to_owned())
}

fn by_directive(rule: &str, code: &str, text: &str) -> ((String, String, String), &'static str) {
    (triple(rule, code, text), "inline directive")
}

fn by_configured_ignore(
    rule: &str,
    code: &str,
    text: &str,
) -> ((String, String, String), &'static str) {
    (triple(rule, code, text), "configured ignore")
}

fn messages<'outcome>(
    outcome: &'outcome PolicyOutcome,
    rules: &[&str],
) -> Vec<(&'outcome str, &'outcome str, Option<&'outcome str>)> {
    of_rules(&outcome.diagnostics, rules)
        .map(|diagnostic| {
            (
                diagnostic.rule().as_str(),
                diagnostic.message(),
                diagnostic.help(),
            )
        })
        .collect()
}

fn declared_at() -> Location {
    Location {
        source: SourceId::new(0),
        span: Span::new(ByteOffset::new(0), ByteOffset::new(2)).unwrap(),
    }
}

fn ignore(selector: SuppressionSelector, location: IgnoreLocation) -> ConfiguredIgnore {
    ConfiguredIgnore {
        declared_at: declared_at(),
        selector,
        location,
    }
}

fn whole(rule: &str) -> SuppressionSelector {
    SuppressionSelector::WholeRule {
        rule: RuleId::new(rule).unwrap(),
    }
}
