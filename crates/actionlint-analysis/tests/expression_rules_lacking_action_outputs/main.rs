use actionlint_diagnostic::Severity;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::ReferenceUnavailability;
use actionlint_project_model::UnavailableReference;
use actionlint_project_model::UsesSiteId;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_rule_analysis::subjects::DocumentFile;
use actionlint_rule_analysis::subjects::Expression;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::indoc;

const NEVER_REPORTED: RuleCode = RuleCode::new("never-reported", Severity::Error);

struct ChecksEachExpression;

impl Rule for ChecksEachExpression {
    type Subject = Expression;

    const METADATA: RuleMetadata =
        RuleMetadata::new("checks-each-expression", "test rule", &[&NEVER_REPORTED]);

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

    const METADATA: RuleMetadata =
        RuleMetadata::new("checks-each-document", "test rule", &[&NEVER_REPORTED]);

    fn check<'project>(
        &self,
        _subject: &&'project ProjectDocument,
        _context: &RuleContext<'project, DocumentFile>,
        _report: &mut Reporter,
    ) {
    }
}

#[test]
fn an_expression_rule_leaves_unchecked_each_expression_that_reads_outputs_of_an_unavailable_action()
{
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
    let unchecked_rules_and_locations: Vec<(&str, &str)> = report
        .completeness
        .incomplete_rule_analyses()
        .iter()
        .map(|analysis| {
            (
                analysis.rule.as_str(),
                project
                    .source(analysis.unchecked_location.source)
                    .unwrap()
                    .slice(analysis.unchecked_location.span)
                    .unwrap(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: unchecked_rules_and_locations,
        expected: [(
            "checks-each-expression",
            "${{ steps.checkout.outputs.missing }}"
        )]
    );
}
