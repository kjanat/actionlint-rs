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

#[test]
fn invoke_expression_and_listings_count_only_at_command_position() {
    let script = indoc! {r#"
        Write-Output iex
        Write-Output ls env:
        iex $code
        $result = Invoke-Expression $code
        Get-ChildItem env:
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, POWERSHELL).unlisted,
        expected: vec![
            (UnlistedEnvironmentReadForm::EvaluatedCode, "iex"),
            (UnlistedEnvironmentReadForm::EvaluatedCode, "Invoke"),
            (UnlistedEnvironmentReadForm::WholeEnvironment, "Get-ChildItem env:"),
        ]
    );
}

#[test]
fn a_braced_environment_variable_is_a_read_or_a_set() {
    let script = indoc! {r#"
        Write-Output ${env:OLD}
        ${env:NEW} = 'value'
    "#};
    let mut variables = reads(&["OLD"]);
    variables.push((EnvironmentVariableAccess::Set, "NEW"));
    similar_asserts::assert_eq!(actual: read(script, POWERSHELL).variables, expected: variables);
}

#[test]
fn named_parameters_bind_before_positional_ones() {
    let script = indoc! {r#"
        Add-Content -Value 'bad' $env:GITHUB_OUTPUT
        Set-Content -LiteralPath $env:GITHUB_ENV 'A=1'
        Write-Host -Separator '-' 'a' 'b'
    "#};
    let reading = read(script, POWERSHELL);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![printed("a-b\n", "'a' 'b'")],
            vec![
                appended(RunnerFile::Output, "bad\n", "$env:GITHUB_OUTPUT"),
                (
                    RunnerFile::Environment,
                    RunnerFileWriteMode::Truncate,
                    Some("A=1\n".to_owned()),
                    "$env:GITHUB_ENV"
                ),
            ]
        )
    );
}

#[test]
fn no_newline_joins_the_values_without_separators_or_a_final_line_feed() {
    let script = indoc! {r#"
        Set-Content -Path $env:GITHUB_OUTPUT -Value 'name=' -NoNewline
        Add-Content -Path $env:GITHUB_OUTPUT -Value 'value'
        'a','b' | Add-Content -NoNewline $env:GITHUB_STEP_SUMMARY
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, POWERSHELL).runner_files,
        expected: vec![
            (
                RunnerFile::Output,
                RunnerFileWriteMode::Truncate,
                Some("name=".to_owned()),
                "$env:GITHUB_OUTPUT"
            ),
            appended(RunnerFile::Output, "value\n", "$env:GITHUB_OUTPUT"),
            appended(RunnerFile::StepSummary, "ab", "$env:GITHUB_STEP_SUMMARY"),
        ]
    );
}

#[test]
fn write_host_prints_past_a_redirection_or_a_pipeline() {
    let script = indoc! {r#"
        Write-Host 'x' > $env:GITHUB_OUTPUT
        Write-Host 'y' | Out-File $env:GITHUB_OUTPUT
        'z' | Out-File -Append:$true $env:GITHUB_ENV
    "#};
    let reading = read(script, POWERSHELL);
    similar_asserts::assert_eq!(
        actual: (reading.printed, reading.runner_files),
        expected: (
            vec![printed("x\n", "'x'"), printed("y\n", "'y'")],
            vec![appended(RunnerFile::Environment, "z\n", "$env:GITHUB_ENV")]
        )
    );
}

#[test]
fn a_what_if_write_is_unknown_and_a_named_input_object_is_written() {
    let script = indoc! {r#"
        Set-Content -Path $env:GITHUB_OUTPUT -Value 'invalid' -WhatIf
        Write-Output -InputObject 'name<<EOF' >> $env:GITHUB_OUTPUT
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, POWERSHELL).runner_files,
        expected: vec![
            (
                RunnerFile::Output,
                RunnerFileWriteMode::Truncate,
                None,
                "$env:GITHUB_OUTPUT"
            ),
            appended(RunnerFile::Output, "name<<EOF\n", "$env:GITHUB_OUTPUT"),
        ]
    );
}

#[test]
fn a_braced_variable_inside_a_string_is_read() {
    similar_asserts::assert_eq!(
        actual: read("Write-Output \"${env:HEAD_REF}\"\n", POWERSHELL).variables,
        expected: reads(&["HEAD_REF"])
    );
}

#[test]
fn a_write_inside_a_condition_function_or_loop_has_unknown_text() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        'ran=1' >> $env:GITHUB_OUTPUT
        if ($env:DEBUG) {
            'debug' >> $env:GITHUB_OUTPUT
        }
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, POWERSHELL).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "ran=1\n", "$env:GITHUB_OUTPUT"),
            unknown("$env:GITHUB_OUTPUT"),
        ]
    );
}

#[test]
fn an_unmodelled_parameter_operator_command_or_call_writes_unknown_text() {
    let unknown = |destination| {
        (
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            None,
            destination,
        )
    };
    let script = indoc! {r#"
        'a=1' >> $env:GITHUB_OUTPUT
        '{0}=1' -f 'b' >> $env:GITHUB_OUTPUT
        Get-Date | Out-File -Append $env:GITHUB_OUTPUT
        Add-Content -Path $env:GITHUB_OUTPUT -Value 'c=1' -Encoding unicode
        'd=1' | Tee-Object -FilePath $env:GITHUB_OUTPUT -Append
        [IO.File]::AppendAllText($env:GITHUB_OUTPUT, "e=1`n")
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, POWERSHELL).runner_files,
        expected: vec![
            appended(RunnerFile::Output, "a=1\n", "$env:GITHUB_OUTPUT"),
            unknown("$env:GITHUB_OUTPUT"),
            unknown("$env:GITHUB_OUTPUT"),
            unknown("$env:GITHUB_OUTPUT"),
            unknown("$env:GITHUB_OUTPUT"),
            unknown("AppendAllText"),
        ]
    );
}

#[test]
fn an_item_command_with_a_named_environment_path_is_an_unlisted_read() {
    let script = indoc! {r#"
        (Get-Item -Path Env:HEAD_REF).Value
        Get-Content -LiteralPath env:BASE_REF
        Test-Path Env:\MODE
        Get-Item -Path ${env:TEMP}
    "#};
    similar_asserts::assert_eq!(
        actual: read(script, POWERSHELL).unlisted,
        expected: vec![
            (UnlistedEnvironmentReadForm::WholeEnvironment, "Get-Item -Path Env:"),
            (UnlistedEnvironmentReadForm::WholeEnvironment, "Get-Content -LiteralPath env:"),
            (UnlistedEnvironmentReadForm::WholeEnvironment, "Test-Path Env:"),
        ]
    );
}
