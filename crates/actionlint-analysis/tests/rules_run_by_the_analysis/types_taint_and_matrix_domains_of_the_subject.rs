use std::sync::Arc;
use std::sync::Mutex;

use actionlint_github_actions_expressions::taint::TaintSource;
use actionlint_github_actions_expressions::taint::tainted_values_in_rendered_text;
use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::typed_expressions::ExpressionMeaning;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::rule_runner::RuleSet;
use actionlint_rule_analysis::subjects::Expression;
use actionlint_rule_analysis::subjects::Job;
use actionlint_workflow_documents::model_queries::MatrixDomains;
use indoc::indoc;

use crate::common::add_workflow;

#[derive(Debug, Clone, PartialEq)]
struct ExpressionTypeAndUntrustedPaths {
    document: String,
    expression: String,
    value_type: Option<ValueType>,
    untrusted_paths: Vec<String>,
}

fn expression_type_and_untrusted_paths(
    document: &str,
    expression: &str,
    value_type: Option<ValueType>,
    untrusted_paths: &[&str],
) -> ExpressionTypeAndUntrustedPaths {
    ExpressionTypeAndUntrustedPaths {
        document: document.to_owned(),
        expression: expression.to_owned(),
        value_type,
        untrusted_paths: untrusted_paths
            .iter()
            .map(|path| (*path).to_owned())
            .collect(),
    }
}

struct RecordsTheTypeAndUntrustedPathsOfEveryExpression {
    recorded: Arc<Mutex<Vec<ExpressionTypeAndUntrustedPaths>>>,
}

impl Rule for RecordsTheTypeAndUntrustedPathsOfEveryExpression {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "records-expression-types-and-untrusted-paths",
        "test rule",
        &[],
    );

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        _report: &mut Reporter,
    ) {
        let value_type = match &subject.meaning {
            ExpressionMeaning::Analyzed(analysis) => Some(analysis.value_type.clone()),
            ExpressionMeaning::NotAnalyzedBecauseOfSyntaxErrors => None,
        };
        let untrusted_paths = tainted_values_in_rendered_text(&subject.expression.expression)
            .into_iter()
            .flat_map(|tainted| match tainted.source {
                TaintSource::UntrustedEventInput { paths } => paths,
                TaintSource::Secret { name } => vec![format!("secrets.{name}")],
            })
            .collect();
        self.recorded
            .lock()
            .unwrap()
            .push(ExpressionTypeAndUntrustedPaths {
                document: subject.document.source().name().to_owned(),
                expression: subject
                    .document
                    .source()
                    .slice(subject.expression.delimited_span)
                    .unwrap()
                    .to_owned(),
                value_type,
                untrusted_paths,
            });
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MatrixKeyNames {
    NoMatrix,
    Keys(Vec<String>),
    Undetermined,
}

struct RecordsTheMatrixKeysOfEveryJob {
    recorded: Arc<Mutex<Vec<(String, MatrixKeyNames)>>>,
}

impl Rule for RecordsTheMatrixKeysOfEveryJob {
    type Subject = Job;

    const METADATA: RuleMetadata = RuleMetadata::new("records-matrix-keys", "test rule", &[]);

    fn check<'project>(
        &self,
        subject: &&'project actionlint_workflow_documents::model::Job,
        _context: &RuleContext<'project, Job>,
        _report: &mut Reporter,
    ) {
        let keys = match actionlint_workflow_documents::model_queries::matrix_domains_of(subject) {
            MatrixDomains::NoMatrix => MatrixKeyNames::NoMatrix,
            MatrixDomains::Keys(keys) => {
                MatrixKeyNames::Keys(keys.into_iter().map(|key| key.name).collect())
            }
            MatrixDomains::Undetermined => MatrixKeyNames::Undetermined,
        };
        self.recorded
            .lock()
            .unwrap()
            .push((subject.id.value.clone(), keys));
    }
}

#[test]
fn an_expression_rule_receives_the_types_and_taint_of_its_own_workflow() {
    let mut builder = ProjectBuilder::new();
    add_workflow(
        &mut builder,
        "called.yml",
        indoc! {r#"
            on:
              workflow_call:
                inputs:
                  count:
                    type: number
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ inputs.count }} ${{ github.event.issue.title }}
        "#},
    );
    add_workflow(
        &mut builder,
        "dispatched.yml",
        indoc! {r#"
            on:
              workflow_dispatch:
                inputs:
                  count:
                    type: string
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ inputs.count }}
        "#},
    );
    let project = builder.build();
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let rules = RuleSet::new()
        .with_rule(RecordsTheTypeAndUntrustedPathsOfEveryExpression {
            recorded: Arc::clone(&recorded),
        })
        .unwrap();
    analyze(&project, &rules);
    similar_asserts::assert_eq!(
        actual: recorded.lock().unwrap().clone(),
        expected: [
            expression_type_and_untrusted_paths(
                "called.yml",
                "${{ inputs.count }}",
                Some(ValueType::Number),
                &[]
            ),
            expression_type_and_untrusted_paths(
                "called.yml",
                "${{ github.event.issue.title }}",
                Some(ValueType::Any),
                &["github.event.issue.title"]
            ),
            expression_type_and_untrusted_paths(
                "dispatched.yml",
                "${{ inputs.count }}",
                Some(ValueType::String),
                &[]
            ),
        ]
    );
}

#[test]
fn a_job_rule_reads_the_matrix_domains_of_its_own_job() {
    let mut builder = ProjectBuilder::new();
    add_workflow(
        &mut builder,
        "ci.yml",
        indoc! {r#"
            on: push
            jobs:
              with-matrix:
                runs-on: ubuntu-latest
                strategy:
                  matrix:
                    os: [ubuntu-latest, windows-latest]
                    node: [20, 22]
                steps:
                  - run: echo
              without-matrix:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    let project = builder.build();
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let rules = RuleSet::new()
        .with_rule(RecordsTheMatrixKeysOfEveryJob {
            recorded: Arc::clone(&recorded),
        })
        .unwrap();
    analyze(&project, &rules);
    similar_asserts::assert_eq!(
        actual: recorded.lock().unwrap().clone(),
        expected: [
            (
                "with-matrix".to_owned(),
                MatrixKeyNames::Keys(vec!["node".to_owned(), "os".to_owned()])
            ),
            ("without-matrix".to_owned(), MatrixKeyNames::NoMatrix),
        ]
    );
}
