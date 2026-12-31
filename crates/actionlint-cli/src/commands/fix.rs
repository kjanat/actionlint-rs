use indoc::formatdoc;
use std::fmt::Write as _;
use std::path::PathBuf;

use actionlint::CheckedProject;
use actionlint::check_verdict;
use actionlint::report_rendering::ReportFormat;
use actionlint::report_rendering::TerminalColors;
use actionlint::report_rendering::render_check_summary;
use actionlint::report_rendering::render_incompleteness_note_lines;
use actionlint::report_rendering::render_pretty_report;
use actionlint::report_rendering::render_rule_defect_lines;
use actionlint_diagnostics::FixSelection;
use actionlint_diagnostics::SkippedFix;
use actionlint_diagnostics::SkippedFixReason;
use actionlint_diagnostics::SourceEditability;
use actionlint_diagnostics::apply_text_edits;
use actionlint_diagnostics::plan_fixes;
use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_semantic::DocumentOrigin;
use actionlint_semantic::Project;
use fujo::Arg;
use fujo::CliError;
use fujo::Command;
use fujo::Flag;
use fujo::Optional;
use fujo::Required;
use fujo::flag;

use super::check::count_of_hidden_remote_findings;
use super::check::exit_status_of;
use super::check::filter_analyses_to_detail;
use super::check::paths_argument;
use super::check::projects_with_analyses;
use super::check::run_check;
use super::check::terminal_colors_for;
use crate::file_writes::FixedFile;
use crate::file_writes::commit_replacements;
use crate::file_writes::stage_replacements;
use crate::native_check_host::NativeCheckHost;
use crate::operational_failure::operational_failure;
use crate::project_input_flags::ProjectInputFlags;
use crate::project_input_flags::project_input_flags;
use crate::report_detail_flags::ReportDetailFlags;
use crate::report_detail_flags::report_detail;
use crate::report_detail_flags::report_detail_flags;
use crate::runner_input_flags::RunnerInputFlags;
use crate::runner_input_flags::runner_input_flags;
use crate::terminal_output::hidden_remote_findings_lines;
use crate::terminal_output::unified_diff;

fujo::inputs! {
    pub struct FixInputs => FixValues {
        paths: Arg<Vec<PathBuf>, Optional>,
        include_suggested: Flag<bool, Required>,
        diff: Flag<bool, Required>,
        detail: ReportDetailFlags,
        project: ProjectInputFlags,
        runners: RunnerInputFlags,
    }
}

fn editability(project: &Project, source: SourceId) -> SourceEditability {
    let editable = project.documents().iter().any(|document| {
        document.source().id() == source && document.origin() == DocumentOrigin::ProjectFile
    });
    if editable {
        SourceEditability::Editable
    } else {
        SourceEditability::NotEditable
    }
}

fn describe_skipped(project: &Project, skipped: &SkippedFix<'_>, text: &mut String) {
    let origin = skipped.diagnostic.origin();
    let location = project
        .source(origin.source)
        .map_or_else(String::new, |source| {
            match source.line_column(origin.span.start(), ColumnUnit::UnicodeScalarValues) {
                Some(position) => format!(
                    "{}:{}:{} ",
                    source.name(),
                    position.one_based_line,
                    position.one_based_column
                ),
                None => format!("{} ", source.name()),
            }
        });
    let _ = writeln!(
        text,
        "  {location}{}/{}: {}",
        skipped.diagnostic.rule(),
        skipped.diagnostic.code(),
        skipped.fix.title()
    );
    let (reason, help) = match skipped.reason {
        SkippedFixReason::NeedsReview => (
            "the fix needs review",
            Some("pass --include-suggested to apply it"),
        ),
        SkippedFixReason::EditsASourceThatIsNotEditable => {
            ("the fix edits a file outside the checked project", None)
        }
        SkippedFixReason::OverlapsAnEarlierFix => (
            "the fix edits text that an earlier fix edits",
            Some(RUN_FIX_AGAIN),
        ),
    };
    let _ = writeln!(text, "    reason: {reason}");
    if let Some(help) = help {
        let _ = writeln!(text, "    help: {help}");
    }
}

const RUN_FIX_AGAIN: &str = "run actionlint fix again";

fn fix_sources(
    checked: &[CheckedProject],
    selection: FixSelection,
    skipped_text: &mut String,
    skipped_count: &mut usize,
) -> Result<Vec<FixedFile>, CliError> {
    let mut fixed = Vec::new();
    for project in checked {
        let plan = plan_fixes(
            project
                .analysis
                .diagnostics
                .iter()
                .map(|finding| finding.diagnostic()),
            selection,
            |source| editability(&project.project, source),
        );
        for skipped in &plan.skipped {
            describe_skipped(&project.project, skipped, skipped_text);
            *skipped_count += 1;
        }
        for (source, edits) in plan.edited_sources() {
            let Some(text) = project.project.source(source) else {
                continue;
            };
            let after = apply_text_edits(text.text(), edits).map_err(|error| {
                operational_failure("FIX_FAILED", format!("{}: {error}", text.name()))
            })?;
            fixed.push(FixedFile {
                path: text.name().to_owned(),
                original_text: text.text().to_owned(),
                fixed_text: after,
            });
        }
    }
    Ok(fixed)
}

pub fn fix_command() -> Command {
    let include_suggested =
        flag::boolean("include-suggested").describe("Also apply fixes that need review");
    let diff =
        flag::boolean("diff").describe("Print the edits as a unified diff and write no files");
    Command::new("fix")
        .describe("Apply safe fixes, check the files again and report the remaining findings")
        .inputs(FixInputs {
            paths: paths_argument(),
            include_suggested,
            diff,
            detail: report_detail_flags(),
            project: project_input_flags(),
            runners: runner_input_flags(),
        })
        .action(|context, values: FixValues<'_>, ()| {
            let selection = if *values.include_suggested {
                FixSelection::SafeFixesAndFixesThatNeedReview
            } else {
                FixSelection::SafeFixes
            };
            let host = NativeCheckHost::new();
            let checked = run_check(
                &host,
                values.paths,
                &values.project,
                &values.runners,
                context.out,
            )?;
            let mut skipped = String::new();
            let mut skipped_count = 0;
            let fixed = fix_sources(&checked, selection, &mut skipped, &mut skipped_count)?;
            let mut status = String::new();
            if skipped_count > 0 {
                let noun = if skipped_count == 1 { "fix" } else { "fixes" };
                status = formatdoc!(r#"
                    Skipped {skipped_count} {noun}:
                    {skipped}"#);
            }
            if *values.diff {
                let diff: String = fixed
                    .iter()
                    .map(|file| unified_diff(&file.path, &file.original_text, &file.fixed_text))
                    .collect();
                context.out.raw_stdout(&diff);
                if fixed.is_empty() {
                    context.out.raw_stderr("No fixes to preview.\n");
                }
                context.out.raw_stderr(&status);
                return Ok(());
            }
            let write_failure = |failure| operational_failure("FIX_WRITE_FAILED", failure);
            let staged = stage_replacements(&fixed).map_err(write_failure)?;
            let replacements = commit_replacements(staged).map_err(write_failure)?;
            let mut written = String::new();
            for path in &replacements.written {
                let _ = writeln!(written, "Fixed {path}");
            }
            for path in &replacements.changed_since_check {
                let _ = writeln!(
                    written,
                    "Skipped {path}: the file changed after the check read it"
                );
                let _ = writeln!(written, "    help: {RUN_FIX_AGAIN}");
            }
            if replacements.written.is_empty() {
                written.push_str("No fixes written.\n");
            }
            context.out.raw_stderr(&written);
            context.out.raw_stderr(&status);
            let rechecked = run_check(
                &host,
                values.paths,
                &values.project,
                &values.runners,
                context.out,
            )?;
            let detail = report_detail(&values.detail);
            let shown = filter_analyses_to_detail(&rechecked, detail);
            let analyses = projects_with_analyses(&rechecked, &shown);
            context.out.raw_stdout(&render_pretty_report(
                &analyses,
                terminal_colors_for(context.out.options().color),
            ));
            context.out.raw_stderr(&render_rule_defect_lines(
                &analyses,
                TerminalColors::Disabled,
            ));
            context.out.raw_stderr(&render_incompleteness_note_lines(
                &analyses,
                TerminalColors::Disabled,
            ));
            context
                .out
                .raw_stderr(&render_check_summary(&analyses, ReportFormat::Pretty));
            context.out.raw_stderr(&hidden_remote_findings_lines(
                count_of_hidden_remote_findings(&rechecked),
                detail,
            ));
            context
                .out
                .set_exit_code(exit_status_of(check_verdict(&rechecked)));
            Ok(())
        })
}

#[cfg(test)]
mod tests {
    use actionlint_diagnostics::Diagnostic;
    use actionlint_diagnostics::DiagnosticCode;
    use actionlint_diagnostics::Fix;
    use actionlint_diagnostics::FixApplicability;
    use actionlint_diagnostics::Location;
    use actionlint_diagnostics::RuleId;
    use actionlint_diagnostics::Severity;
    use actionlint_diagnostics::TextEdit;
    use actionlint_diagnostics::source_text::ByteOffset;
    use actionlint_diagnostics::source_text::SourceId;
    use actionlint_diagnostics::source_text::Span;
    use actionlint_semantic::DocumentRole;
    use actionlint_semantic::ProjectBuilder;
    use actionlint_workflow::model::DocumentKind;

    use super::*;

    fn located(source: SourceId) -> Location {
        Location {
            source,
            span: Span::new(ByteOffset::new(0), ByteOffset::new(2))
                .unwrap_or(Span::empty_at(ByteOffset::ZERO)),
        }
    }

    #[test]
    fn skipped_fixes_name_their_location_rule_title_and_reason() {
        let mut builder = ProjectBuilder::new();
        let document = builder
            .add_document(
                "ci.yml",
                "on: push\n",
                DocumentKind::Workflow,
                DocumentRole::DeclaredByCaller(DocumentKind::Workflow),
            )
            .unwrap();
        let other = builder.add_source("config.toml", "a = 1\n").unwrap();
        let release = builder
            .add_document(
                "release.yml",
                concat!("on: push\n", "# \u{e9} jobs\n"),
                DocumentKind::Workflow,
                DocumentRole::DeclaredByCaller(DocumentKind::Workflow),
            )
            .unwrap();
        let project = builder.build();
        similar_asserts::assert_eq!(
            actual: editability(&project, document.source()),
            expected: SourceEditability::Editable
        );
        similar_asserts::assert_eq!(actual: editability(&project, other), expected: SourceEditability::NotEditable);
        let diagnostic = Diagnostic::new(
            RuleId::new("sample-rule").unwrap(),
            DiagnosticCode::new("sample-code").unwrap(),
            Severity::Warning,
            located(document.source()),
            "message",
        );
        let fix = Fix::new(
            "Rewrite",
            FixApplicability::NeedsReview,
            vec![TextEdit {
                location: located(other),
                replacement: String::new(),
            }],
        )
        .unwrap();
        let unknown_source = Diagnostic::new(
            RuleId::new("sample-rule").unwrap(),
            DiagnosticCode::new("sample-code").unwrap(),
            Severity::Warning,
            located(SourceId::new(9)),
            "message",
        );
        let after_two_byte_character_on_second_line = Diagnostic::new(
            RuleId::new("sample-rule").unwrap(),
            DiagnosticCode::new("sample-code").unwrap(),
            Severity::Warning,
            Location {
                source: release.source(),
                span: Span::new(ByteOffset::new(14), ByteOffset::new(18)).unwrap(),
            },
            "message",
        );
        let mut text = String::new();
        for (diagnostic, reason) in [
            (&diagnostic, SkippedFixReason::NeedsReview),
            (
                &after_two_byte_character_on_second_line,
                SkippedFixReason::NeedsReview,
            ),
            (&diagnostic, SkippedFixReason::EditsASourceThatIsNotEditable),
            (&unknown_source, SkippedFixReason::OverlapsAnEarlierFix),
        ] {
            describe_skipped(
                &project,
                &SkippedFix {
                    diagnostic,
                    fix: &fix,
                    reason,
                },
                &mut text,
            );
        }
        similar_asserts::assert_eq!(
            actual: text,
            expected: concat!(
                "  ci.yml:1:1 sample-rule/sample-code: Rewrite\n",
                "    reason: the fix needs review\n",
                "    help: pass --include-suggested to apply it\n",
                "  release.yml:2:5 sample-rule/sample-code: Rewrite\n",
                "    reason: the fix needs review\n",
                "    help: pass --include-suggested to apply it\n",
                "  ci.yml:1:1 sample-rule/sample-code: Rewrite\n",
                "    reason: the fix edits a file outside the checked project\n",
                "  sample-rule/sample-code: Rewrite\n",
                "    reason: the fix edits text that an earlier fix edits\n",
                "    help: run actionlint fix again\n",
            ),
        );
    }
}
