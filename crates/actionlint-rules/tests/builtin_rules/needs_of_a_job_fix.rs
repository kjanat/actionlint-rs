use crate::common::applied_workflow_fixes;
use crate::common::workflow_findings;
use actionlint_diagnostics::FixApplicability;
use indoc::indoc;

const RULE: &str = "expression-reference";

const JOBS_THAT_CAN_BE_NEEDED: &str = indoc! {r#"
    on: push
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: make
      lint:
        runs-on: ubuntu-latest
        steps:
          - run: make lint
      "true":
        runs-on: ubuntu-latest
        steps:
          - run: make check
"#};

fn workflow_with_the_job(deploy: &str) -> String {
    format!("{JOBS_THAT_CAN_BE_NEEDED}{deploy}")
}

/// The title and the fixed `deploy` job of each fix that needs review.
fn fixed_jobs(deploy: &str) -> Vec<(String, String)> {
    let line_end = if deploy.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let before = JOBS_THAT_CAN_BE_NEEDED.replace('\n', line_end);
    applied_workflow_fixes(&format!("{before}{deploy}"), RULE)
        .into_iter()
        .filter(|fix| fix.applicability == FixApplicability::NeedsReview)
        .map(|fix| {
            similar_asserts::assert_eq!(actual: fix.codes_after_fix, expected: Vec::<String>::new());
            (
                fix.title,
                fix.fixed_text.strip_prefix(&before).unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn the_missing_job_is_added_to_each_way_of_writing_needs() {
    let steps = |job: &str| {
        format!(
            concat!(
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - run: echo \"${{{{ needs.{}.result }}}}\"\n"
            ),
            job
        )
    };
    for (written, fixed) in [
        ("", "    needs: build\n"),
        ("    needs: lint\n", "    needs: [lint, build]\n"),
        ("    needs: [lint]\n", "    needs: [lint, build]\n"),
        (
            "    needs: [lint, ] # after the checks\n",
            "    needs: [lint, build, ] # after the checks\n",
        ),
        (
            concat!("    needs:\n", "      - lint\n"),
            concat!("    needs:\n", "      - lint\n", "      - build\n"),
        ),
        (
            concat!("    needs:\n", "    - lint # the \"- lint\" job\n"),
            concat!(
                "    needs:\n",
                "    - lint # the \"- lint\" job\n",
                "    - build\n"
            ),
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: fixed_jobs(&format!("  deploy:\n{written}{}", steps("build"))),
            expected: [(
                r#"Add "build" to needs"#.to_owned(),
                format!("  deploy:\n{fixed}{}", steps("build"))
            )],
            "{written}"
        );
    }
}

#[test]
fn a_job_id_that_yaml_reads_as_a_boolean_is_added_in_quotes() {
    let job = |needs: &str| {
        format!(
            concat!(
                "  deploy:\n",
                "    needs: {}\n",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - run: echo \"${{{{ needs.true.result }}}}\"\n"
            ),
            needs
        )
    };
    similar_asserts::assert_eq!(
        actual: fixed_jobs(&job("lint")),
        expected: [(r#"Add "true" to needs"#.to_owned(), job(r#"[lint, "true"]"#))]
    );
}

#[test]
fn an_added_line_ends_like_the_other_lines_of_the_file() {
    let job = |needs: &str| {
        format!(
            concat!(
                "  deploy:\n",
                "{}",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - run: echo \"${{{{ needs.build.result }}}}\"\n"
            ),
            needs
        )
        .replace('\n', "\r\n")
    };
    for (written, fixed) in [
        (
            concat!("    needs:\n", "      - lint # first\n"),
            concat!("    needs:\n", "      - lint # first\n", "      - build\n"),
        ),
        ("", "    needs: build\n"),
    ] {
        similar_asserts::assert_eq!(
            actual: fixed_jobs(&job(written)),
            expected: [(r#"Add "build" to needs"#.to_owned(), job(fixed))],
            "{written:?}"
        );
    }
}

#[test]
fn a_job_that_already_waits_for_the_reading_job_gets_a_reason_and_no_fix() {
    let text = workflow_with_the_job(concat!(
        "  deploy:\n",
        "    runs-on: ubuntu-latest\n",
        "    steps:\n",
        "      - run: echo \"${{ needs.report.result }} ${{ needs.deploy.result }}\"\n",
        "  report:\n",
        "    needs: deploy\n",
        "    runs-on: ubuntu-latest\n",
        "    steps:\n",
        "      - run: echo\n"
    ));
    similar_asserts::assert_eq!(
        actual: workflow_findings(&text, RULE)
            .into_iter()
            .map(|finding| finding.message)
            .collect::<Vec<_>>(),
        expected: [
            r#"needs.report is always empty because job "report" waits for job "deploy""#,
            r#"needs.deploy is always empty because job "deploy" can't need itself"#,
        ]
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(&text, RULE), expected: []);
}

#[test]
fn a_last_item_in_quotes_over_two_lines_stays_whole() {
    let job = |added: &str| {
        format!(
            concat!(
                "  deploy:\n",
                "    needs:\n",
                "      - \"li\\\n",
                "        nt\" # first\n",
                "{}",
                "    runs-on: ubuntu-latest\n",
                "    steps:\n",
                "      - run: echo \"${{{{ needs.build.result }}}}\"\n"
            ),
            added
        )
    };
    similar_asserts::assert_eq!(
        actual: fixed_jobs(&job("")),
        expected: [(r#"Add "build" to needs"#.to_owned(), job("      - build\n"))]
    );
}
