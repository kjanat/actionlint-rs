use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::builtin_rule_set;
use indoc::indoc;

use crate::common::ProjectFixture;

fn origins_and_uses(text: &str, rule: &str) -> Vec<(String, Vec<String>)> {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", text);
    let project = fixture.build();
    let report = analyze(&project, &builtin_rule_set().unwrap());
    report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.rule().as_str() == rule)
        .map(|diagnostic| {
            let source = project.source(diagnostic.origin().source).unwrap();
            (
                source.slice(diagnostic.origin().span).unwrap().to_owned(),
                diagnostic
                    .reported_through()
                    .iter()
                    .map(|location| source.slice(location.span).unwrap().to_owned())
                    .collect(),
            )
        })
        .collect()
}

fn owned(origin: &str, uses: &[&str]) -> (String, Vec<String>) {
    (
        origin.to_owned(),
        uses.iter().map(|text| (*text).to_owned()).collect(),
    )
}

#[test]
fn a_script_behind_an_anchor_used_by_two_steps_is_reported_once_with_its_alias() {
    let text = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: &script echo "::set-output name=a::b" $UNQUOTED
              - run: *script
    "#};
    assert_eq!(
        origins_and_uses(text, "deprecated-commands"),
        [owned("set-output", &["*script"])]
    );
    assert_eq!(
        origins_and_uses(text, "shellcheck"),
        [owned("$UNQUOTED", &["*script"])]
    );
}

#[test]
fn a_step_behind_an_anchor_is_reported_through_every_alias() {
    let text = indoc! {r#"
        on: push
        jobs:
          first:
            runs-on: ubuntu-latest
            steps:
              - &step
                id: 1st
                run: echo
          second:
            runs-on: ubuntu-latest
            steps:
              - *step
          third:
            runs-on: ubuntu-latest
            steps:
              - *step
    "#};
    assert_eq!(
        origins_and_uses(text, "step-id"),
        [owned("1st", &["*step", "*step"])]
    );
}

#[test]
fn a_finding_outside_the_aliased_value_has_no_use_sites() {
    let text = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: &script echo
                id: 1st
              - run: *script
                id: 2nd
    "#};
    assert_eq!(
        origins_and_uses(text, "step-id"),
        [owned("1st", &[]), owned("2nd", &[])]
    );
}

#[test]
fn a_job_value_behind_an_anchor_is_reported_through_its_alias() {
    let text = indoc! {r#"
        on: push
        jobs:
          first:
            runs-on: ubuntu-latest
            container: &container
              image: 'docker://'
            steps:
              - run: echo
          second:
            runs-on: ubuntu-latest
            container: *container
            steps:
              - run: echo
    "#};
    assert_eq!(
        origins_and_uses(text, "container-image"),
        [owned("'docker://'", &["*container"])]
    );
}

#[test]
fn a_matrix_behind_an_anchor_is_reported_through_its_alias() {
    let text = indoc! {r#"
        on: push
        jobs:
          first:
            runs-on: ubuntu-latest
            strategy: &strategy
              matrix:
                os: [a, a]
            steps:
              - run: echo
          second:
            runs-on: ubuntu-latest
            strategy: *strategy
            steps:
              - run: echo
    "#};
    assert_eq!(
        origins_and_uses(text, "matrix"),
        [owned("a", &["*strategy"])]
    );
}

#[test]
fn a_job_environment_behind_an_anchor_is_reported_through_its_alias() {
    let text = indoc! {r#"
        on: push
        jobs:
          first:
            runs-on: ubuntu-latest
            env: &env
              A: ${{ unknown.context }}
            steps:
              - run: echo
          second:
            runs-on: ubuntu-latest
            env: *env
            steps:
              - run: echo
    "#};
    assert_eq!(
        origins_and_uses(text, "expression-reference"),
        [owned("unknown", &["*env"])]
    );
}

#[test]
fn a_whole_job_behind_an_anchor_is_reported_through_its_alias() {
    let text = indoc! {r#"
        on: push
        jobs:
          first: &job
            runs-on: ubuntu-latest
            container: 'docker://'
            steps:
              - run: echo
          second: *job
    "#};
    assert_eq!(
        origins_and_uses(text, "container-image"),
        [owned("'docker://'", &["*job"])]
    );
}

#[test]
fn a_value_nested_below_a_step_field_is_reported_through_its_alias() {
    let text = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v4
                with:
                  ref: &ref ${{ unknown.context }}
              - uses: actions/checkout@v4
                with:
                  ref: *ref
    "#};
    assert_eq!(
        origins_and_uses(text, "expression-reference"),
        [owned("unknown", &["*ref"])]
    );
}

#[test]
fn a_workflow_value_behind_an_anchor_is_reported_through_its_alias() {
    let text = indoc! {r#"
        on: push
        env:
          A: &script ${{ unknown.context }}
          B: *script
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#};
    assert_eq!(
        origins_and_uses(text, "expression-reference"),
        [owned("unknown", &["*script"])]
    );
}

#[test]
fn a_lowering_problem_behind_an_anchor_is_reported_once_through_its_alias() {
    let text = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - &bad { uses: example/action }
              - *bad
    "#};
    assert_eq!(
        origins_and_uses(text, "syntax-check"),
        [owned("example/action", &["*bad"])]
    );
}

#[test]
fn a_lowering_problem_that_only_the_alias_position_causes_stays_at_the_alias() {
    let text = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - name: &reference example/action
                run: echo
              - uses: *reference
    "#};
    assert_eq!(
        origins_and_uses(text, "syntax-check"),
        [owned("*reference", &[])]
    );
}
