use actionlint_project_model::step_shells::ShellDialect;
use actionlint_run_script_reading::RunnerFile;
use actionlint_run_script_reading::ScriptReaderLanguage;
use actionlint_run_script_reading::literal_runner_file_contents;
use actionlint_run_script_reading::literal_standard_output_lines;
use actionlint_run_script_reading::read_script;
use indoc::indoc;

const BASH: ScriptReaderLanguage = ScriptReaderLanguage::PosixShell(ShellDialect::Bash);

fn lines(script: &str, language: ScriptReaderLanguage) -> Vec<(String, &str)> {
    literal_standard_output_lines(&read_script(script, language).standard_output)
        .into_iter()
        .map(|line| (line.text, &script[line.byte_range]))
        .collect()
}

fn contents(script: &str) -> Vec<(RunnerFile, String, &str)> {
    literal_runner_file_contents(&read_script(script, BASH).runner_file_writes)
        .into_iter()
        .map(|contents| {
            (
                contents.file,
                contents.text,
                &script[contents.destination_byte_range],
            )
        })
        .collect()
}

#[test]
fn printed_lines_join_their_parts_and_stop_before_unknown_output() {
    let script = indoc! {r#"
        printf 'a'
        printf 'b\n'
        echo -n 'partial'
        make
        echo 'after'
    "#};
    similar_asserts::assert_eq!(
        actual: lines(script, BASH),
        expected: vec![("ab".to_owned(), "'a'")]
    );
}

#[test]
fn a_last_line_without_a_line_feed_counts_and_a_carriage_return_before_a_line_feed_goes() {
    let script = indoc! {r#"
        print('first')
        print('last', end='')
    "#};
    similar_asserts::assert_eq!(
        actual: (
            lines(script, ScriptReaderLanguage::Python),
            lines("printf 'one\\ntwo'\n", BASH)
        ),
        expected: (
            vec![("first".to_owned(), "'first'"), ("last".to_owned(), "'last'")],
            vec![
                ("one".to_owned(), "'one\\ntwo'"),
                ("two".to_owned(), "'one\\ntwo'")
            ]
        )
    );
}

#[test]
fn a_truncating_write_starts_the_file_again_and_unknown_text_drops_the_file() {
    let script = indoc! {r#"
        echo 'stale' >> "$GITHUB_OUTPUT"
        echo 'a=1' > "$GITHUB_OUTPUT"
        echo 'b=2' >> "$GITHUB_OUTPUT"
        echo 'X=1' >> "$GITHUB_ENV"
        cat extra.env >> "$GITHUB_ENV"
        echo '# Report' >> "$GITHUB_STEP_SUMMARY"
    "#};
    similar_asserts::assert_eq!(
        actual: contents(script),
        expected: vec![
            (
                RunnerFile::Output,
                indoc! {"
                    a=1
                    b=2
                "}
                .to_owned(),
                "\"$GITHUB_OUTPUT\""
            ),
            (
                RunnerFile::StepSummary,
                "# Report\n".to_owned(),
                "\"$GITHUB_STEP_SUMMARY\""
            ),
        ]
    );
}

#[test]
fn printed_lines_keep_the_order_the_script_prints_them_in() {
    let script = indoc! {r#"
        echo '::notice: bad'; { true; } | { cat; }
    "#};
    similar_asserts::assert_eq!(
        actual: lines(script, BASH),
        expected: vec![("::notice: bad".to_owned(), "'::notice: bad'")]
    );
}

#[test]
fn a_carriage_return_ends_a_printed_line_and_one_before_a_line_feed_ends_only_one() {
    let script = indoc! {r#"
        printf 'ordinary\r::notice: bad\n'
        printf 'split\r'
        printf '\nafter\n'
    "#};
    similar_asserts::assert_eq!(
        actual: lines(script, BASH)
            .into_iter()
            .map(|(text, _)| text)
            .collect::<Vec<_>>(),
        expected: vec!["ordinary", "::notice: bad", "split", "after"]
    );
}

#[test]
fn runner_file_writes_keep_the_order_the_script_makes_them_in() {
    let script = indoc! {r#"
        { echo stale; echo 'x=1' > "$GITHUB_OUTPUT"; } >> "$GITHUB_OUTPUT"
    "#};
    similar_asserts::assert_eq!(
        actual: contents(script)
            .into_iter()
            .map(|(file, text, _)| (file, text))
            .collect::<Vec<_>>(),
        expected: vec![(RunnerFile::Output, "x=1\n".to_owned())]
    );
}
