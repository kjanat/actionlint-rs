use actionlint_diagnostic::Location;
use actionlint_diagnostic::Severity;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectDocument;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_rule_analysis::subjects::DocumentFile;
use actionlint_source_text::ByteOffset;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::DocumentKind;

const SHARED_CODE: RuleCode = RuleCode::new("shared", Severity::Warning);

struct ReportsOneFindingWithTwoRelatedLocations;

fn location_of(document: &ProjectDocument, text: &str) -> Location {
    let start = document.source().text().find(text).unwrap();
    let span = Span::new(
        ByteOffset::new(u32::try_from(start).unwrap()),
        ByteOffset::new(u32::try_from(start + text.len()).unwrap()),
    )
    .unwrap();
    Location {
        source: document.source().id(),
        span,
    }
}

impl Rule for ReportsOneFindingWithTwoRelatedLocations {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata =
        RuleMetadata::new("reports-related-locations", "test rule", &[&SHARED_CODE]);

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        if subject.source().name() != "first.yml" {
            return;
        }
        let Some(second) = context
            .project()
            .documents()
            .iter()
            .find(|document| document.source().name() == "second.yml")
        else {
            return;
        };
        let span = subject.source().full_span();
        for related in ["on", "push", "on"] {
            report.report_with_related_locations(
                &SHARED_CODE,
                span,
                &[location_of(second, related)],
                "shared name",
            );
        }
    }
}

#[test]
fn equal_findings_merge_their_related_locations_in_another_document() {
    let mut builder = ProjectBuilder::new();
    for name in ["first.yml", "second.yml"] {
        builder
            .add_document(
                name,
                "on: push\n",
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
    }
    let rules = RuleSet::new()
        .with_rule(ReportsOneFindingWithTwoRelatedLocations)
        .unwrap();
    let project = builder.build();
    let report = analyze(&project, &rules);
    let related: Vec<Vec<(&str, &str)>> = report
        .diagnostics
        .iter()
        .map(|diagnostic| {
            diagnostic
                .related_locations()
                .iter()
                .map(|location| {
                    let source = project.source(location.source).unwrap();
                    (source.name(), source.slice(location.span).unwrap())
                })
                .collect()
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: related,
        expected: [[("second.yml", "on"), ("second.yml", "push")]]
    );
}
