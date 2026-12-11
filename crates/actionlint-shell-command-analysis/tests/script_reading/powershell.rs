use actionlint_shell_command_analysis::{
    EnvironmentVariableAccess, RunnerFile, RunnerFileWriteMode, ScriptReaderLanguage,
    UnlistedEnvironmentReadForm,
};
use indoc::indoc;

use crate::{appended, printed, read, reads};

const POWERSHELL: ScriptReaderLanguage = ScriptReaderLanguage::PowerShell;

#[test]
fn a_powershell_script_reads_variables_prints_and_appends_to_the_output_file() {
    let script = indoc! {r#"
        $version = $env:VERSION
        $token = [Environment]::GetEnvironmentVariable('TOKEN')
        $env:MODE = 'release'
        Write-Output '::notice::Built'
        Write-Host "version=$version"
        'ready=true' >> $env:GITHUB_OUTPUT
        "count=1" | Out-File -FilePath $env:GITHUB_OUTPUT -Append
        Add-Content -Path $env:GITHUB_ENV -Value 'A=1'
    "#};
    let reading = read(script, POWERSHELL);
    let mut variables = reads(&["VERSION", "TOKEN"]);
    variables.push((EnvironmentVariableAccess::Set, "MODE"));
    variables.extend(reads(&["GITHUB_OUTPUT", "GITHUB_OUTPUT", "GITHUB_ENV"]));
    similar_asserts::assert_eq!(actual: reading.variables, expected: variables);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![
                printed("::notice::Built\n", "'::notice::Built'"),
                (None, "\"version=$version\""),
            ],
            vec![
                appended(RunnerFile::Output, "ready=true\n", "$env:GITHUB_OUTPUT"),
                appended(RunnerFile::Output, "count=1\n", "$env:GITHUB_OUTPUT"),
                appended(RunnerFile::Environment, "A=1\n", "$env:GITHUB_ENV"),
            ]
        )
    );
}

#[test]
fn set_content_on_a_path_variable_replaces_the_file() {
    let script = indoc! {r#"
        $summary = $env:GITHUB_STEP_SUMMARY
        Set-Content -Path $summary -Value '# Report'
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, POWERSHELL).runner_files,
        expected: vec![(
            RunnerFile::StepSummary,
            RunnerFileWriteMode::Truncate,
            Some("# Report\n".to_owned()),
            "$summary"
        )]
    );
}

#[test]
fn listings_computed_names_and_invoke_expression_are_unlisted_reads() {
    let script = indoc! {r#"
        Get-ChildItem env:
        $value = [Environment]::GetEnvironmentVariable($name)
        Invoke-Expression $command
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, POWERSHELL).unlisted,
        expected: vec![
            (UnlistedEnvironmentReadForm::WholeEnvironment, "Get-ChildItem env:"),
            (UnlistedEnvironmentReadForm::ComputedName, "$name"),
            (UnlistedEnvironmentReadForm::EvaluatedCode, "Invoke"),
        ]
    );
}

#[test]
fn an_expandable_string_reads_the_variables_it_expands() {
    let script = indoc! {r#"
        Write-Output "$env:HEAD_REF"
        Write-Output '$env:LITERAL'
        Add-Content "$env:GITHUB_OUTPUT" 'ok=1'
    "#};
    let reading = read(script, POWERSHELL);
    similar_asserts::assert_eq!(
        actual: (reading.variables, reading.runner_files),
        expected: (
            reads(&["HEAD_REF", "GITHUB_OUTPUT"]),
            vec![appended(RunnerFile::Output, "ok=1\n", "\"$env:GITHUB_OUTPUT\"")]
        )
    );
}

#[test]
fn a_reassigned_path_variable_names_no_runner_file() {
    let script = indoc! {r#"
        $path = $env:GITHUB_OUTPUT
        $path = 'local.txt'
        Add-Content -Path $path -Value 'debug'
    "#};
    similar_asserts::assert_eq!(actual: read(script, POWERSHELL).runner_files, expected: vec![]);
}
