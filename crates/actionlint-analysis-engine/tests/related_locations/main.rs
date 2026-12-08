use actionlint_analysis_engine::analyze;
use actionlint_diagnostic::{Location, Severity};
use actionlint_project_model::{DocumentKind, DocumentRole, ProjectBuilder, ProjectDocument};
use actionlint_rule_api::{
    DocumentFile, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RuleSet,
};
use actionlint_source_text::{ByteOffset, SourceId, Span};

const SHARED_CODE: RuleCode = RuleCode {
    name: "shared",
    default_severity: Severity::Warning,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

struct ReportsOneFindingWithTwoRelatedLocations;

fn location(source: u32, start: u32, end: u32) -> Location {
    Location {
        source: SourceId::new(source),
        span: Span::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap(),
    }
}

impl Rule for ReportsOneFindingWithTwoRelatedLocations {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "reports-related-locations",
        description: "test rule",
        codes: &[&SHARED_CODE],
    };

    fn check<'project>(
        &self,
        subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        report: &mut Reporter,
    ) {
        if subject.source().name() != "first.yml" {
            return;
        }
        let span = subject.source().full_span();
        for related in [location(1, 0, 2), location(1, 3, 5), location(1, 0, 2)] {
            report.report_with_related_locations(&SHARED_CODE, span, &[related], "shared name");
        }
    }
}

#[test]
fn equal_findings_merge_their_related_locations() {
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
    let report = analyze(&builder.build(), &rules);
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(
        report.diagnostics[0].related_locations(),
        [location(1, 0, 2), location(1, 3, 5)]
    );
}
