use crate::common::{
    Finding, ProjectFixture, applied_fix, applied_workflow_fixes, findings, manifest_findings,
    texts, workflow_findings,
};
use actionlint_diagnostic::FixApplicability;
use indoc::indoc;

const RULE: &str = "numeric-values";
const TRAILING: &str = "trailing-zero-float";

fn codes_and_texts(found: &[Finding]) -> Vec<(&str, &str)> {
    found
        .iter()
        .map(|finding| (finding.code.as_str(), finding.text.as_str()))
        .collect()
}

fn reported_texts(found: &[Finding]) -> Vec<&str> {
    found.iter().map(|finding| finding.text.as_str()).collect()
}

#[test]
fn numeric_values_reports_the_go_trailing_zero_probes() {
    let found = workflow_findings(
        include_str!("testdata/numeric_values/projects-trailing_zero_floats-probes.yaml"),
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&found),
        expected: [
            "1.0", "3.10", ".0", "+1.0", "-0.0", "2.0", "1.0", "3.10", "3.10", "3.10", "100.0",
            "3.10", "1.30"
        ]
        .map(|text| (TRAILING, text))
    );
    similar_asserts::assert_eq!(
        actual: [&found[1], &found[4]].map(|finding| {
            (
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref(),
            )
        }),
        expected: [
            (
                "3.10",
                "YAML reads the unquoted 3.10 as the number 3.1",
                Some("quote it to keep \"3.10\"")
            ),
            (
                "-0.0",
                "YAML reads the unquoted -0.0 as a number without its trailing zeros",
                Some("quote it to keep \"-0.0\"")
            ),
        ]
    );
}

#[test]
fn numeric_values_reports_the_go_max_parallel_fixture() {
    let found = workflow_findings(
        include_str!("testdata/numeric_values/err-invalid_int_at_max_parallel.yaml"),
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&found),
        expected: [
            ("truncated", "3.141592"),
            ("non-positive", "0"),
            ("non-positive", "-4"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: found[0].message,
        expected: "GitHub truncates max-parallel 3.141592 to 3"
    );
    similar_asserts::assert_eq!(
        actual: found[2].message,
        expected: "max-parallel -4 is not greater than zero, so GitHub runs every combination at once"
    );
    let fractions = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              a:
                runs-on: ubuntu-latest
                strategy:
                  max-parallel: 0.5
                steps:
                  - run: echo
              b:
                runs-on: ubuntu-latest
                strategy:
                  max-parallel: .nan
                steps:
                  - run: echo
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&fractions),
        expected: [
            ("non-positive", "0.5"),
            ("truncated", "0.5"),
            ("max-parallel-out-of-range", ".nan"),
        ]
    );
}

#[test]
fn every_environment_block_matrix_value_and_input_of_a_workflow_is_checked() {
    let found = workflow_findings(
        indoc! {r#"
            on: push
            env:
              TOP: 1.0
            jobs:
              test:
                runs-on: ubuntu-latest
                env:
                  JOB: 2.0
                container:
                  image: node
                  env:
                    CONTAINER: 3.0
                services:
                  db:
                    image: postgres
                    env:
                      SERVICE: 4.0
                strategy:
                  matrix:
                    nested:
                      - {a: [5.0]}
                    include:
                      - extra: {b: 6.0}
                    exclude:
                      - nested: 7.0
                steps:
                  - parallel:
                      - run: echo
                        env:
                          PARALLEL: 8.0
                  - uses: actions/setup-python@v6
                    env:
                      STEP: 9.0
                    with:
                      python-version: 3.10
                      quoted: "3.10"
                      single: '3.10'
                      tagged: !!float 3.10
                      block: |
                        3.10
                      computed: ${{ 3.10 }}
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: reported_texts(&found),
        expected: [
            "1.0", "2.0", "3.0", "4.0", "5.0", "6.0", "8.0", "9.0", "3.10"
        ]
    );
}

#[test]
fn composite_steps_are_checked() {
    let found = manifest_findings(
        include_str!("testdata/numeric_values/projects-trailing_zero_floats-composite-action.yaml"),
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: texts(&found),
        expected: [
            ("action.yml", TRAILING, "24.0"),
            ("action.yml", TRAILING, "3.10")
        ]
    );
}

#[test]
fn reusable_workflow_inputs_are_checked_only_when_the_callee_reads_a_string() {
    let mut fixture = ProjectFixture::new();
    let callee = fixture.workflow(
        ".github/workflows/reusable.yaml",
        include_str!("testdata/numeric_values/projects-trailing_zero_floats-reusable.yaml"),
    );
    fixture.workflow(
        ".github/workflows/call.yaml",
        include_str!("testdata/numeric_values/projects-trailing_zero_floats-call.yaml"),
    );
    fixture.resolve_jobs_to_workflow("./workflows/reusable.yaml", callee);
    similar_asserts::assert_eq!(
        actual: texts(&findings(&fixture.build(), RULE)),
        expected: [(".github/workflows/call.yaml", TRAILING, "3.10")]
    );
}

#[test]
fn max_parallel_outside_the_range_github_loads_is_rejected_at_load() {
    let found = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              largest-loaded:
                runs-on: ubuntu-latest
                strategy:
                  max-parallel: 2147483647
                steps:
                  - run: echo
              above-31-bits:
                runs-on: ubuntu-latest
                strategy:
                  max-parallel: 2147483648
                steps:
                  - run: echo
              hexadecimal:
                runs-on: ubuntu-latest
                strategy:
                  max-parallel: 0x1FFFFFFFF
                steps:
                  - run: echo
              infinite:
                runs-on: ubuntu-latest
                strategy:
                  max-parallel: .inf
                steps:
                  - run: echo
              negative-infinite:
                runs-on: ubuntu-latest
                strategy:
                  max-parallel: -.inf
                steps:
                  - run: echo
              not-a-number:
                runs-on: ubuntu-latest
                strategy:
                  max-parallel: .nan
                steps:
                  - run: echo
              negative-above-32-bits:
                runs-on: ubuntu-latest
                strategy:
                  max-parallel: -4294967296
                steps:
                  - run: echo
              negative-inside-32-bits:
                runs-on: ubuntu-latest
                strategy:
                  max-parallel: -3000000000
                steps:
                  - run: echo
        "#},
        RULE,
    );
    let wordings: Vec<(&str, &str, &str, Option<&str>)> = found
        .iter()
        .map(|finding| {
            (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.as_str(),
                finding.help.as_deref(),
            )
        })
        .collect();
    let help = Some("write a whole number from 1 to 2147483647");
    similar_asserts::assert_eq!(
        actual: wordings,
        expected: [
            (
                "max-parallel-out-of-range",
                "2147483648",
                "max-parallel 2147483648 is above 2147483647, and GitHub rejects the workflow file",
                help,
            ),
            (
                "max-parallel-out-of-range",
                "0x1FFFFFFFF",
                "max-parallel 0x1FFFFFFFF is above 2147483647, and GitHub rejects the workflow file",
                help,
            ),
            (
                "max-parallel-out-of-range",
                ".inf",
                "max-parallel .inf is infinite, and GitHub rejects the workflow file",
                help,
            ),
            (
                "max-parallel-out-of-range",
                "-.inf",
                "max-parallel -.inf is infinite, and GitHub rejects the workflow file",
                help,
            ),
            (
                "max-parallel-out-of-range",
                ".nan",
                "max-parallel .nan is not a number, and GitHub rejects the workflow file",
                help,
            ),
            (
                "max-parallel-out-of-range",
                "-4294967296",
                "max-parallel -4294967296 does not fit in 32 bits, and GitHub rejects the workflow file",
                help,
            ),
            (
                "non-positive",
                "-3000000000",
                "max-parallel -3000000000 is not greater than zero, so GitHub runs every combination at once",
                None,
            ),
        ]
    );
}

#[test]
fn an_unquoted_decimal_with_a_trailing_zero_is_quoted_unless_an_alias_repeats_it() {
    similar_asserts::assert_eq!(
        actual: applied_workflow_fixes(
            indoc! {r#"
                on: push
                env:
                  PYTHON: 3.10
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    strategy:
                      matrix:
                        version: [3.10, 3.9]
                    steps:
                      - run: echo
            "#},
            RULE,
        ),
        expected: [
            applied_fix(
                "Quote \"3.10\"",
                FixApplicability::Safe,
                indoc! {r#"
                    on: push
                    env:
                      PYTHON: "3.10"
                    jobs:
                      test:
                        runs-on: ubuntu-latest
                        strategy:
                          matrix:
                            version: [3.10, 3.9]
                        steps:
                          - run: echo
                "#},
                &[TRAILING],
            ),
            applied_fix(
                "Quote \"3.10\"",
                FixApplicability::Safe,
                indoc! {r#"
                    on: push
                    env:
                      PYTHON: 3.10
                    jobs:
                      test:
                        runs-on: ubuntu-latest
                        strategy:
                          matrix:
                            version: ["3.10", 3.9]
                        steps:
                          - run: echo
                "#},
                &[TRAILING],
            ),
        ]
    );
    let aliased = indoc! {r#"
        on: push
        env:
          PYTHON: &python 3.10
        jobs:
          test:
            runs-on: ubuntu-latest
            env:
              AGAIN: *python
            steps:
              - run: echo
    "#};
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&workflow_findings(aliased, RULE)),
        expected: [(TRAILING, "3.10")]
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(aliased, RULE), expected: []);
}
