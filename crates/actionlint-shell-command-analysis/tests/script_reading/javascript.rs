use actionlint_shell_command_analysis::{
    EnvironmentVariableAccess, RunnerFile, RunnerFileWriteMode, ScriptReaderLanguage,
    UnlistedEnvironmentReadForm,
};
use indoc::indoc;

use crate::{appended, printed, read, reads};

const JAVASCRIPT: ScriptReaderLanguage = ScriptReaderLanguage::JavaScript;

#[test]
fn a_node_script_reads_variables_destructures_the_environment_and_appends_to_files() {
    let script = indoc! {r#"
        const fs = require('fs');
        const { VERSION, TOKEN: token, REGION = 'eu' } = process.env;
        const home = process.env.HOME;
        process.env['MODE'] = 'release';
        fs.appendFileSync(process.env.GITHUB_OUTPUT, 'ready=true\n');
        const summary = process.env['GITHUB_STEP_SUMMARY'];
        fs.writeFileSync(summary, '# Report\n', { flag: 'a' });
        console.log('::notice::Built', 'now');
        console.log(`version=${VERSION}`);
    "#};
    let reading = read(script, JAVASCRIPT);
    let mut variables = reads(&["VERSION", "TOKEN", "REGION", "HOME"]);
    variables.push((EnvironmentVariableAccess::Set, "MODE"));
    variables.extend(reads(&["GITHUB_OUTPUT", "GITHUB_STEP_SUMMARY"]));
    similar_asserts::assert_eq!(actual: reading.variables, expected: variables);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![
                printed("::notice::Built now\n", "'::notice::Built', 'now'"),
                (None, "`version=${VERSION}`"),
            ],
            vec![
                appended(RunnerFile::Output, "ready=true\n", "process.env.GITHUB_OUTPUT"),
                appended(RunnerFile::StepSummary, "# Report\n", "summary"),
            ]
        )
    );
}

#[test]
fn deno_and_bun_read_their_environment_objects() {
    let script = indoc! {r#"
        const port = Deno.env.get("PORT");
        Deno.env.set("MODE", "test");
        const name = Bun.env.NAME;
        await Deno.writeTextFile(Deno.env.get("GITHUB_OUTPUT")!, "ok=1\n", { append: true });
    "#};
    let reading = read(script, JAVASCRIPT);
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.runner_files),
        expected: (
            vec![
                (EnvironmentVariableAccess::Read, "PORT"),
                (EnvironmentVariableAccess::Set, "MODE"),
                (EnvironmentVariableAccess::Read, "NAME"),
                (EnvironmentVariableAccess::Read, "GITHUB_OUTPUT"),
            ],
            vec![(
                RunnerFile::Output,
                RunnerFileWriteMode::Append,
                Some("ok=1\n".to_owned()),
                "Deno.env.get(\"GITHUB_OUTPUT\")!"
            )]
        )
    );
}

#[test]
fn computed_keys_spreads_and_eval_are_unlisted_reads() {
    let script = indoc! {r#"
        const value = process.env[key];
        const copy = { ...process.env };
        const { A, ...rest } = process.env;
        eval(code);
    "#};
    let reading = read(script, JAVASCRIPT);
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.unlisted),
        expected: (
            reads(&["A"]),
            vec![
                (UnlistedEnvironmentReadForm::ComputedName, "process.env["),
                (UnlistedEnvironmentReadForm::WholeEnvironment, "process.env"),
                (UnlistedEnvironmentReadForm::WholeEnvironment, "...rest"),
                (UnlistedEnvironmentReadForm::EvaluatedCode, "eval"),
            ]
        )
    );
}

#[test]
fn a_template_literal_reads_the_variables_of_its_expressions_and_a_template_behind_an_escape_is_unknown()
 {
    let script = indoc! {r#"
        console.log(`${process.env.HEAD_REF}`);
        console.log('::notic\${{ inputs.suffix }}');
    "#};
    let reading = read(script, JAVASCRIPT);
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.printed),
        expected: (
            reads(&["HEAD_REF"]),
            vec![
                (None, "`${process.env.HEAD_REF}`"),
                (None, "'::notic\\${{ inputs.suffix }}'"),
            ]
        )
    );
}
