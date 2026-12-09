use crate::github_probe_runs;
use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_project_model::RepositoryFileMode;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
    RunStep, RunStepView,
};
use actionlint_semantic_facts::{
    EffectiveShell, EffectiveWorkingDirectory, RunnerPlatform, WorkspaceCheckout,
};
use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_model::Templated;

pub struct ExecutableBit;

pub const SCRIPT_WITHOUT_EXECUTABLE_BIT: RuleCode = RuleCode {
    name: "script-without-executable-bit",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::StepOrJobFailsWhenReached(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::SCRIPT_WITHOUT_EXECUTABLE_BIT_PROBE],
        },
    ),
};

impl Rule for ExecutableBit {
    type Subject = RunStep;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "executable-bit",
        description: "Report repository scripts that a run step executes directly while Git records them without the executable bit",
        codes: &[&SCRIPT_WITHOUT_EXECUTABLE_BIT],
    };

    fn check<'project>(
        &self,
        subject: &RunStepView<'project>,
        context: &RuleContext<'project, RunStep>,
        report: &mut Reporter,
    ) {
        let settings = context.inherited();
        if settings.runner.platform != RunnerPlatform::MacOsOrLinux
            || context.preceding().workspace
                != WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository
            || !runs_in_bash_or_sh(settings.shell)
            || settings.environment.may_alter_shell_startup()
        {
            return;
        }
        let Some(directory) = working_directory(settings.working_directory) else {
            return;
        };
        let Some(Templated::Literal(script)) = &subject.run.script else {
            return;
        };
        let Some(invocation) = first_script_invocation(&script.value) else {
            return;
        };
        let Some(path) = repository_path(&directory, invocation.word) else {
            return;
        };
        if context.project().repository_file_mode(&path)
            != Some(RepositoryFileMode::NonExecutableFile)
        {
            return;
        }
        let span = context
            .scope()
            .document
            .source()
            .slice(script.span)
            .and_then(|source| word_span_in_source(source, script.span, &script.value, &invocation))
            .unwrap_or(script.span);
        report.report(
            &SCRIPT_WITHOUT_EXECUTABLE_BIT,
            span,
            DiagnosticWording::stating(format!(
                "script \"{path}\" runs as a program, and Git records it without the executable bit"
            ))
            .with_help(format!(
                "run git update-index --chmod=+x -- \"{path}\", or call its interpreter"
            )),
        );
    }
}

fn runs_in_bash_or_sh(shell: EffectiveShell<'_>) -> bool {
    match shell {
        EffectiveShell::Selected {
            selection: Templated::Literal(selection),
            ..
        } => matches!(selection.value.to_ascii_lowercase().as_str(), "bash" | "sh"),
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::MacOsOrLinux,
        }
        | EffectiveShell::JobContainerDefault => true,
        EffectiveShell::Selected { .. }
        | EffectiveShell::RunnerDefault { .. }
        | EffectiveShell::Undetermined => false,
    }
}

fn working_directory(directory: EffectiveWorkingDirectory<'_>) -> Option<Vec<String>> {
    match directory {
        EffectiveWorkingDirectory::Workspace => Some(Vec::new()),
        EffectiveWorkingDirectory::Selected {
            directory: Templated::Literal(directory),
            ..
        } => normalized_segments(&[], &directory.value),
        EffectiveWorkingDirectory::Selected { .. } | EffectiveWorkingDirectory::Undetermined => {
            None
        }
    }
}

fn repository_path(directory: &[String], script: &str) -> Option<String> {
    normalized_segments(directory, script).map(|segments| segments.join("/"))
}

fn normalized_segments(base: &[String], relative: &str) -> Option<Vec<String>> {
    if relative.starts_with(['/', '~']) {
        return None;
    }
    let mut segments = base.to_vec();
    for segment in relative.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop()?;
            }
            name => segments.push(name.to_owned()),
        }
    }
    Some(segments)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ScriptInvocation<'script> {
    word: &'script str,
    line_index: usize,
}

const SHELL_COMMANDS_WITHOUT_EFFECT: &[&str] = &["echo", ":", "true"];

fn first_script_invocation(script: &str) -> Option<ScriptInvocation<'_>> {
    for (line_index, line) in script.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let first = line
            .split_once(|character: char| character.is_ascii_whitespace())
            .map_or(line, |(first, _)| first);
        if !line.split_ascii_whitespace().all(is_plain_shell_word) {
            return None;
        }
        if SHELL_COMMANDS_WITHOUT_EFFECT.contains(&first) {
            continue;
        }
        let invokes_path = first.contains('/') && !first.starts_with('-') && !first.contains('=');
        return invokes_path.then_some(ScriptInvocation {
            word: first,
            line_index,
        });
    }
    None
}

fn is_plain_shell_word(word: &str) -> bool {
    word.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"._/:=,+@%-".contains(&byte))
}

fn word_span_in_source(
    source: &str,
    scalar_span: Span,
    script: &str,
    invocation: &ScriptInvocation<'_>,
) -> Option<Span> {
    let mut cursor = 0;
    for (line_index, line) in script.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let found = cursor + source.get(cursor..)?.find(line)?;
        if line_index == invocation.line_index {
            let start = scalar_span.start().to_usize() + found;
            let end = start + invocation.word.len();
            return Span::new(ByteOffset::from_usize(start)?, ByteOffset::from_usize(end)?);
        }
        cursor = found + line.len();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_shell_of_a_job_container_is_sh() {
        assert!(runs_in_bash_or_sh(EffectiveShell::JobContainerDefault));
        assert!(!runs_in_bash_or_sh(EffectiveShell::Undetermined));
    }
}
