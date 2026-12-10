use actionlint_analysis_engine::analyze;
use actionlint_diagnostic::Severity;
use actionlint_project_model::{
    DocumentKind, DocumentRole, ProjectBuilder, ProjectDocument, ReferenceUnavailability,
    UnavailableReference, UsesSiteId,
};
use actionlint_rule_api::{
    DocumentFile, Expression, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    RuleSet,
};
use actionlint_semantic_facts::ExpressionOccurrence;
use indoc::indoc;

const NEVER_REPORTED: RuleCode = RuleCode {
    name: "never-reported",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

struct ChecksEachExpression;

impl Rule for ChecksEachExpression {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "checks-each-expression",
        description: "test rule",
        codes: &[&NEVER_REPORTED],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        _subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        _report: &mut Reporter,
    ) {
    }
}

struct ChecksEachDocument;

impl Rule for ChecksEachDocument {
    type Subject = DocumentFile;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "checks-each-document",
        description: "test rule",
        codes: &[&NEVER_REPORTED],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        _subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        _report: &mut Reporter,
    ) {
    }
}

#[test]
fn an_expression_rule_lacks_facts_at_each_expression_that_reads_outputs_of_an_unavailable_action() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            indoc! {r#"
                on: push
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - id: checkout
                        uses: actions/checkout@v4
                      - name: ${{ steps.checkout.outputs.missing }}
                        run: echo
                      - name: ${{ github.sha }}
                        run: echo
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let uses_sites: Vec<(UsesSiteId, String)> = builder
        .uses_sites()
        .into_iter()
        .map(|site| (site.id, site.specification.text.value.clone()))
        .collect();
    for (site, reference) in uses_sites {
        builder
            .record_unavailable_reference(UnavailableReference {
                site,
                reference,
                reason: ReferenceUnavailability::NotCachedWhileOffline,
            })
            .unwrap();
    }
    let project = builder.build();
    let rules = RuleSet::new()
        .with_rule(ChecksEachExpression)
        .unwrap()
        .with_rule(ChecksEachDocument)
        .unwrap();
    let report = analyze(&project, &rules);
    let rules_lacking_facts: Vec<(&str, &str)> = report
        .completeness
        .incomplete_rule_analyses()
        .iter()
        .map(|analysis| {
            (
                analysis.rule.as_str(),
                project
                    .source(analysis.location_lacking_facts.source)
                    .unwrap()
                    .slice(analysis.location_lacking_facts.span)
                    .unwrap(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: rules_lacking_facts,
        expected: [(
            "checks-each-expression",
            "${{ steps.checkout.outputs.missing }}"
        )]
    );
}
