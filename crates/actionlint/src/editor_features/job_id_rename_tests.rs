use std::path::Path;

use actionlint_diagnostics::source_text::ByteOffset;
use indoc::indoc;

use crate::editor_features::document_snapshot::DocumentSnapshot;
use crate::editor_features::rename::RenamedSymbol;
use crate::editor_features::rename::rename_at;
use crate::editor_features::rename::rename_target_at;

const PATH: &str = ".github/workflows/ci.yml";

fn answer(text: &str, cursor_before: &str, new_id: &str) -> Result<Option<String>, String> {
    let start = text
        .find(cursor_before)
        .unwrap_or_else(|| panic!("{cursor_before:?} is in the text"));
    answer_at(text, start + cursor_before.len(), new_id)
}

fn answer_at(text: &str, cursor: usize, new_id: &str) -> Result<Option<String>, String> {
    let snapshot = DocumentSnapshot::new(PATH, Path::new(PATH), text).unwrap();
    rename_at(&snapshot, ByteOffset::from_usize(cursor).unwrap(), new_id)
        .map(|rename| rename.map(|rename| rename.renamed_text))
        .map_err(|refusal| refusal.statement().to_owned())
}

const WORKFLOW: &str = indoc! {r#"
    on:
      workflow_call:
        outputs:
          version:
            value: ${{ jobs.test.outputs.version }}
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        env:
          test: test
        outputs:
          version: ${{ steps.test.outputs.version }}
        steps:
          - id: test
            run: echo "version=$test" >> "$GITHUB_OUTPUT"
      tested:
        name: test
        needs: test
        runs-on: ubuntu-latest
        steps:
          - run: echo "test ${{ needs.test.outputs.version }} ${{ needs['test'].result }}"
      publish:
        needs: [tested, "TEST", 'test']
        if: needs.Test.result == 'success' && !contains(needs.*.result, 'failure')
        runs-on: ubuntu-latest
        steps:
          - run: echo test
"#};

const RENAMED_WORKFLOW: &str = indoc! {r#"
    on:
      workflow_call:
        outputs:
          version:
            value: ${{ jobs.unit-tests.outputs.version }}
    permissions: {}
    jobs:
      unit-tests:
        runs-on: ubuntu-latest
        env:
          test: test
        outputs:
          version: ${{ steps.test.outputs.version }}
        steps:
          - id: test
            run: echo "version=$test" >> "$GITHUB_OUTPUT"
      tested:
        name: test
        needs: unit-tests
        runs-on: ubuntu-latest
        steps:
          - run: echo "test ${{ needs.unit-tests.outputs.version }} ${{ needs['unit-tests'].result }}"
      publish:
        needs: [tested, "unit-tests", 'unit-tests']
        if: needs.unit-tests.result == 'success' && !contains(needs.*.result, 'failure')
        runs-on: ubuntu-latest
        steps:
          - run: echo test
"#};

#[test]
fn a_job_id_is_renamed_at_its_key_and_at_every_resolved_reference_from_each_of_them() {
    for cursor_before in [
        "jobs:\n  te",
        "needs: te",
        "jobs.te",
        "needs.te",
        "needs['te",
        "[tested, \"TE",
        "if: needs.Te",
    ] {
        similar_asserts::assert_eq!(
            actual: (cursor_before, answer(WORKFLOW, cursor_before, "unit-tests")),
            expected: (cursor_before, Ok(Some(RENAMED_WORKFLOW.to_owned())))
        );
    }
}

#[test]
fn a_step_id_a_job_name_and_an_environment_variable_of_the_same_text_are_no_job_id() {
    similar_asserts::assert_eq!(
        actual: ["- id: te", "name: te", "steps.te"].map(|cursor| answer(WORKFLOW, cursor, "x")),
        expected: [Ok(None), Ok(None), Ok(None)]
    );
    let snapshot = DocumentSnapshot::new(PATH, Path::new(PATH), WORKFLOW).unwrap();
    let symbol_after = |text: &str| {
        let cursor = WORKFLOW.find(text).unwrap() + text.len();
        rename_target_at(&snapshot, ByteOffset::from_usize(cursor).unwrap())
            .unwrap()
            .map(|target| (target.symbol, target.name))
    };
    similar_asserts::assert_eq!(
        actual: [symbol_after("env:\n      te"), symbol_after("needs: te")],
        expected: [
            Some((RenamedSymbol::EnvironmentVariable, "test".to_owned())),
            Some((RenamedSymbol::JobId, "test".to_owned())),
        ]
    );
}

#[test]
fn a_new_id_that_is_invalid_taken_or_already_referred_to_is_refused() {
    let text = WORKFLOW.replace("needs: [tested,", "needs: [tested, missing,");
    let refused = |new_id: &str| answer(&text, "needs: te", new_id).unwrap_err();
    similar_asserts::assert_eq!(
        actual: ["1st", "a b", "__a", "", "null", "Tested", "missing"].map(refused),
        expected: [
            "job id \"1st\" starts with \"1\"",
            "job id \"a b\" contains a space",
            "job id \"__a\" can't start with \"__\"",
            "job id is empty",
            "YAML reads \"null\" as null or a boolean, and a job ID is text",
            "the job on line 17 already has the ID \"tested\"",
            "line 24 already refers to a job \"missing\" that does not exist",
        ]
        .map(str::to_owned)
    );
    similar_asserts::assert_eq!(
        actual: answer(&text, "[tested, missi", "x"),
        expected: Err("no job in this workflow has the ID \"missing\"".to_owned())
    );
}

#[test]
fn a_new_spelling_of_the_same_id_is_no_collision() {
    let renamed = answer(WORKFLOW, "needs: te", "Test").unwrap().unwrap();
    assert!(renamed.contains("jobs:\n  Test:"), "{renamed}");
    assert!(renamed.contains("needs: Test\n"), "{renamed}");
}

fn workflow_with_a_dependent_job(body: &str) -> String {
    let body: String = body.lines().map(|line| format!("    {line}\n")).collect();
    indoc::formatdoc! {"
        on: push
        permissions: {{}}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
          next:
            runs-on: ubuntu-latest
        {body}"}
}

#[test]
fn a_reader_that_the_rename_cannot_follow_refuses_it() {
    let cases = [
        (
            indoc! {r#"
                needs: test
                steps:
                  - run: echo '${{ toJSON(needs) }}'
            "#},
            "the expression on line 12 reads the whole needs context, which has \"test\" as a key",
        ),
        (
            indoc! {r#"
                needs: test
                steps:
                  - run: echo ${{ needs[github.ref_name].result }}
            "#},
            "the expression on line 12 reads needs with a computed key",
        ),
        (
            indoc! {r#"
                needs: test
                steps:
                  - run: echo ${{ needs.test. }}
            "#},
            "the expression on line 12 has syntax errors",
        ),
        (
            indoc! {r#"
                name: &name test
                needs: *name
                steps: []
            "#},
            "a YAML alias repeats \"test\" of line 10 as something other than this job ID",
        ),
        (
            "needs: \"te\\x73t\"\nsteps: []",
            "\"test\" on line 10 is written with YAML escapes or an alias",
        ),
    ];
    let (actual, expected): (Vec<_>, Vec<_>) = cases
        .into_iter()
        .map(|(body, statement)| {
            (
                answer(&workflow_with_a_dependent_job(body), "jobs:\n  te", "unit"),
                Err(statement.to_owned()),
            )
        })
        .unzip();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn a_whole_needs_context_without_the_job_and_an_anchored_needs_list_keep_the_rename() {
    let unrelated = workflow_with_a_dependent_job("steps:\n  - run: echo '${{ toJSON(needs) }}'");
    similar_asserts::assert_eq!(
        actual: answer(&unrelated, "jobs:\n  te", "unit"),
        expected: Ok(Some(unrelated.replace("  test:", "  unit:")))
    );
    let anchored = format!(
        indoc! {r#"
            {}  last:
                needs: *before
                runs-on: ubuntu-latest
                steps: []
        "#},
        workflow_with_a_dependent_job("needs: &before [test]\nsteps: []")
    );
    similar_asserts::assert_eq!(
        actual: answer(&anchored, "&before [te", "unit"),
        expected: Ok(Some(anchored.replace("  test:", "  unit:").replace("[test]", "[unit]")))
    );
}

#[test]
fn two_jobs_with_one_id_refuse_the_rename() {
    let text = indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: a
          Test:
            runs-on: b
    "#};
    for place in ["jobs:\n  te", "  Te"] {
        similar_asserts::assert_eq!(
            actual: answer(text, place, "unit"),
            expected: Err("the jobs on lines 3 and 5 both have the ID \"test\"".to_owned())
        );
    }
}

#[test]
fn an_unparseable_script_does_not_block_job_rename() {
    let text = workflow_with_a_dependent_job(indoc! {r#"
        needs: test
        steps:
          - run: echo "unterminated
    "#});
    similar_asserts::assert_eq!(
        actual: answer(&text, "needs: te", "unit"),
        expected: Ok(Some(text.replace("  test:", "  unit:").replace("needs: test", "needs: unit")))
    );
}

#[test]
fn an_unrelated_needs_expression_neither_starts_nor_receives_a_rename() {
    let text = workflow_with_a_dependent_job(indoc! {r#"
        if: needs.test.result == 'success'
        steps: []
    "#});
    similar_asserts::assert_eq!(
        actual: [answer(&text, "needs.te", "unit"), answer(&text, "jobs:\n  te", "unit")],
        expected: [Ok(None), Ok(Some(text.replace("  test:", "  unit:")))]
    );
}

#[test]
fn parentheses_preserve_the_job_reference_and_its_exact_span() {
    let text = workflow_with_a_dependent_job(indoc! {r#"
        needs: test
        if: (needs).test.result == needs[('test')].result
        steps: []
    "#});
    let expected = text
        .replace("  test:", "  unit:")
        .replace("needs: test", "needs: unit")
        .replace(").test", ").unit")
        .replace("('test')", "('unit')");
    for place in ["jobs:\n  te", "(needs).te", "needs[('te"] {
        similar_asserts::assert_eq!(
            actual: answer(&text, place, "unit"),
            expected: Ok(Some(expected.clone()))
        );
    }
}

#[test]
fn a_comparison_only_blocks_renaming_the_running_job() {
    for id in ["test", "unit"] {
        let condition = format!("- if: ('{id}') == github.job\n        run: echo");
        let text = workflow_with_a_dependent_job("steps: []").replace("- run: echo", &condition);
        similar_asserts::assert_eq!(
            actual: answer(&text, "jobs:\n  te", "unit"),
            expected: Err(format!("the expression on line 7 compares github.job with \"{id}\""))
        );
        let other = workflow_with_a_dependent_job(&format!(
            "steps:\n  {}",
            condition.replace("        run:", "    run:")
        ));
        similar_asserts::assert_eq!(
            actual: answer(&other, "jobs:\n  te", "unit"),
            expected: Ok(Some(other.replace("  test:", "  unit:")))
        );
    }
}

#[test]
fn only_a_reader_of_the_renamed_job_can_capture_a_missing_dependency() {
    for read in ["needs.unit", "needs['unit']", "(needs)[('unit')]"] {
        let body = format!("if: {read}.result == 'success'\nsteps: []");
        let dependent = workflow_with_a_dependent_job(&format!("needs: test\n{body}"));
        similar_asserts::assert_eq!(
            actual: answer(&dependent, "needs: te", "unit"),
            expected: Err("renaming \"test\" to \"unit\" would make needs.unit on line 11 start reading this job".to_owned())
        );
        let unrelated = workflow_with_a_dependent_job(&body);
        similar_asserts::assert_eq!(
            actual: answer(&unrelated, "jobs:\n  te", "unit"),
            expected: Ok(Some(unrelated.replace("  test:", "  unit:")))
        );
    }
}
