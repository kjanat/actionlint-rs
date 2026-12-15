use std::collections::BTreeSet;
use std::ops::Range;

use actionlint_expression_syntax::scan_template_expressions;
use rshellcheck_core::ast::{InnerToken, Token};
use rshellcheck_core::interface::PositionMap;

use actionlint_plugin_sdk::types::{ShellDialect, ShellOption, ShellOptionGroup};

use crate::rshellcheck_run::byte_offset_of;
use crate::shell_script_parsing::{ShellScriptFailsToParse, parsed_shell_script, shell_of};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ExitStatusParameterReadsAfterErrexitCommands {
    HoldsATemplate,
    Found(Vec<Range<usize>>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Errexit {
    On,
    Off,
    Undetermined,
    UndeterminedUntilTheEnd,
}

impl Errexit {
    fn merged(self, other: Self) -> Self {
        if self == other {
            self
        } else if self == Self::UndeterminedUntilTheEnd || other == Self::UndeterminedUntilTheEnd {
            Self::UndeterminedUntilTheEnd
        } else {
            Self::Undetermined
        }
    }
}

/// The Go implementation treats these commands as code that can change `errexit` or redefine
/// `set`.
///
/// - [`errexit.go`, line 199][changes-options]
///
/// [changes-options]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/scripts/errexit.go#L199
const COMMANDS_THAT_RUN_UNSEEN_CODE: [&str; 9] = [
    "set", "eval", ".", "source", "trap", "alias", "enable", "builtin", "command",
];

/// Bash and POSIX sh exit under `errexit` when a simple command fails, except in a condition, in
/// an AND or OR list before its last command, and after `!`. A read of `$?` right after a simple
/// command under `errexit` therefore reads 0.
///
/// - Bash: [`set -e` in the Bash manual][bash-set]
/// - POSIX sh: [`set -e` in POSIX][posix-set]
/// - the analysis: [`errexit.go`, line 15][go-analysis]
/// - a Bash run of the Go cases: [`bash-reference.txt`][bash-capture]
///
/// [bash-set]: https://www.gnu.org/software/bash/manual/html_node/The-Set-Builtin.html
/// [posix-set]: https://pubs.opengroup.org/onlinepubs/9799919799/utilities/V3_chap02.html#tag_19_26
/// [go-analysis]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/scripts/errexit.go#L15
/// [bash-capture]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/conformance/scripts/testdata/bash-reference.txt
pub(crate) fn exit_status_parameter_reads_after_errexit_commands(
    text: &str,
    dialect: ShellDialect,
    shell_command_options: &[ShellOption],
) -> Result<ExitStatusParameterReadsAfterErrexitCommands, ShellScriptFailsToParse> {
    if !scan_template_expressions(text)
        .terminated_expressions
        .is_empty()
    {
        return Ok(ExitStatusParameterReadsAfterErrexitCommands::HoldsATemplate);
    }
    let enabled_at_start = |name: &str| {
        shell_command_options.iter().any(|option| {
            option.group == ShellOptionGroup::Set && option.name == name && option.enabled
        })
    };
    if enabled_at_start("noexec") || enabled_at_start("onecmd") {
        return Ok(ExitStatusParameterReadsAfterErrexitCommands::Found(
            Vec::new(),
        ));
    }
    let (root, positions) = parsed_shell_script(text, shell_of(dialect))?;
    let mut function_names = BTreeSet::new();
    root.visit_preorder(&mut |token: &Token| {
        if let InnerToken::T_Function { name, .. } = token.inner() {
            function_names.insert(name.clone());
        }
    });
    let mut analysis = ExitStatusParameterReadAnalysis {
        text,
        positions: &positions,
        function_names,
        reads: Vec::new(),
    };
    let errexit = if enabled_at_start("errexit") {
        Errexit::On
    } else {
        Errexit::Off
    };
    analysis.statements(&script_commands(&root), errexit, false);
    Ok(ExitStatusParameterReadsAfterErrexitCommands::Found(
        analysis.reads,
    ))
}

fn script_commands(root: &Token) -> Vec<&Token> {
    let mut token = root;
    while let InnerToken::T_Annotation {
        token: annotated, ..
    } = token.inner()
    {
        token = annotated;
    }
    if let InnerToken::T_Script { commands, .. } = token.inner() {
        commands.iter().collect()
    } else {
        vec![token]
    }
}

struct ExitStatusParameterReadAnalysis<'text> {
    text: &'text str,
    positions: &'text PositionMap,
    function_names: BTreeSet<String>,
    reads: Vec<Range<usize>>,
}

enum StatementShape<'token> {
    Simple(&'token [Token], &'token [Token]),
    Negated(&'token Token),
    Backgrounded(&'token Token),
    Compound(&'token Token),
}

fn shape_of(statement: &Token) -> StatementShape<'_> {
    let mut token = statement;
    loop {
        if let InnerToken::T_Annotation { token: inner, .. } = token.inner() {
            token = inner;
        } else if let InnerToken::T_Pipeline { commands, .. } = token.inner()
            && let [command] = commands.as_slice()
        {
            token = command;
        } else if let InnerToken::T_Redirecting { cmd, .. } = token.inner() {
            token = cmd;
        } else {
            break;
        }
    }
    if let InnerToken::T_SimpleCommand { assignments, words } = token.inner() {
        StatementShape::Simple(assignments, words)
    } else if let InnerToken::T_Banged(inner) = token.inner() {
        StatementShape::Negated(inner)
    } else if let InnerToken::T_Backgrounded(inner) = token.inner() {
        StatementShape::Backgrounded(inner)
    } else {
        StatementShape::Compound(token)
    }
}

fn literal_text(word: &Token) -> Option<String> {
    let InnerToken::T_NormalWord(parts) = word.inner() else {
        return None;
    };
    let mut text = String::new();
    for part in parts {
        if let InnerToken::T_Literal(literal) = part.inner() {
            text.push_str(literal);
        } else if let InnerToken::T_SingleQuoted(quoted) = part.inner() {
            text.push_str(quoted);
        } else {
            return None;
        }
    }
    Some(text)
}

fn command_name(words: &[Token]) -> Option<String> {
    words.first().and_then(literal_text)
}

fn holds_a_command_substitution(token: &Token) -> bool {
    let mut found = false;
    token.visit_preorder(&mut |token: &Token| {
        if let InnerToken::T_DollarExpansion(_) | InnerToken::T_Backticked(_) = token.inner() {
            found = true;
        }
    });
    found
}

/// A simple command can fail unless it is `:`, `true`, `set` or `trap`. An assignment without a
/// command fails only through a command substitution.
///
/// - [`errexit.go`, line 181][potentially-failing]
///
/// [potentially-failing]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/scripts/errexit.go#L181
fn can_fail(assignments: &[Token], words: &[Token]) -> bool {
    if words.is_empty() {
        return assignments.iter().any(holds_a_command_substitution);
    }
    !matches!(
        command_name(words).as_deref(),
        Some(":" | "true" | "set" | "trap")
    )
}

/// The `set` options follow the short flags of Bash. `n` stops the commands after it.
///
/// - [`set` in the Bash manual][bash-set]
///
/// [bash-set]: https://www.gnu.org/software/bash/manual/html_node/The-Set-Builtin.html
fn errexit_after_set(arguments: &[Token], errexit: Errexit) -> Errexit {
    const SHORT_FLAGS: &str = "abBCeEfhHkmnptTuvxP";
    let Some(values) = arguments
        .iter()
        .map(literal_text)
        .collect::<Option<Vec<String>>>()
    else {
        return Errexit::Undetermined;
    };
    let mut errexit = errexit;
    let mut values = values.iter();
    while let Some(value) = values.next() {
        let (enables, letters) = if let Some(letters) = value.strip_prefix('-') {
            (true, letters)
        } else if let Some(letters) = value.strip_prefix('+') {
            (false, letters)
        } else {
            break;
        };
        if letters.is_empty() || letters == "-" {
            break;
        }
        for letter in letters.chars() {
            match letter {
                'o' => match values.next().map(String::as_str) {
                    Some("errexit") => errexit = if enables { Errexit::On } else { Errexit::Off },
                    Some("noexec" | "onecmd") if enables => {
                        return Errexit::UndeterminedUntilTheEnd;
                    }
                    Some(_) | None => {}
                },
                'e' => errexit = if enables { Errexit::On } else { Errexit::Off },
                'n' | 't' if enables => return Errexit::UndeterminedUntilTheEnd,
                known if SHORT_FLAGS.contains(known) => {}
                _ => return Errexit::Undetermined,
            }
        }
    }
    errexit
}

impl ExitStatusParameterReadAnalysis<'_> {
    fn byte_range_of(&self, token: &Token) -> Option<Range<usize>> {
        let (start, end) = self.positions.get(&token.id)?;
        let start = byte_offset_of(self.text, start)?;
        let end = byte_offset_of(self.text, end)?.max(start);
        Some(start..end)
    }

    fn statements(&mut self, statements: &[&Token], errexit: Errexit, ignored: bool) -> Errexit {
        let mut errexit = errexit;
        let mut after_a_command_that_can_fail = false;
        for statement in statements {
            let shape = shape_of(statement);
            if let StatementShape::Simple(assignments, words) = shape
                && after_a_command_that_can_fail
                && errexit == Errexit::On
                && !ignored
                && command_name(words).as_deref() != Some("trap")
            {
                for token in assignments.iter().chain(words) {
                    self.record_exit_status_parameter_reads(token);
                }
            }
            match shape {
                StatementShape::Simple(assignments, words) => {
                    errexit = self.simple_command(words, errexit);
                    after_a_command_that_can_fail = can_fail(assignments, words);
                }
                StatementShape::Negated(inner) => {
                    errexit = self.statement(inner, errexit, true);
                    after_a_command_that_can_fail = false;
                }
                StatementShape::Backgrounded(inner) => {
                    self.statement(inner, errexit, true);
                    after_a_command_that_can_fail = false;
                }
                StatementShape::Compound(token) => {
                    errexit = self.compound(token, errexit, ignored);
                    after_a_command_that_can_fail = false;
                }
            }
        }
        errexit
    }

    fn statement(&mut self, statement: &Token, errexit: Errexit, ignored: bool) -> Errexit {
        self.statements(&[statement], errexit, ignored)
    }

    fn record_exit_status_parameter_reads(&mut self, token: &Token) {
        if let InnerToken::T_DollarExpansion(_)
        | InnerToken::T_Backticked(_)
        | InnerToken::T_ProcSub { .. } = token.inner()
        {
            return;
        }
        if let InnerToken::T_DollarBraced { op, .. } = token.inner()
            && literal_text(op).as_deref() == Some("?")
        {
            if let Some(range) = self.byte_range_of(token) {
                self.reads.push(range);
            }
            return;
        }
        for child in token.children() {
            self.record_exit_status_parameter_reads(child);
        }
    }

    fn simple_command(&self, words: &[Token], errexit: Errexit) -> Errexit {
        let Some((name, arguments)) = words.split_first() else {
            return errexit;
        };
        let Some(name) = literal_text(name) else {
            return Errexit::UndeterminedUntilTheEnd;
        };
        if errexit == Errexit::UndeterminedUntilTheEnd {
            return errexit;
        }
        if name == "set" {
            return errexit_after_set(arguments, errexit);
        }
        if self.function_names.contains(&name)
            || COMMANDS_THAT_RUN_UNSEEN_CODE.contains(&name.as_str())
        {
            return Errexit::UndeterminedUntilTheEnd;
        }
        errexit
    }

    fn compound(&mut self, token: &Token, errexit: Errexit, ignored: bool) -> Errexit {
        if let InnerToken::T_BraceGroup(statements) = token.inner() {
            self.statements(&statements.iter().collect::<Vec<_>>(), errexit, ignored)
        } else if let InnerToken::T_Subshell(statements) = token.inner() {
            self.statements(&statements.iter().collect::<Vec<_>>(), errexit, ignored);
            errexit
        } else if let InnerToken::T_AndIf { lhs, rhs } | InnerToken::T_OrIf { lhs, rhs } =
            token.inner()
        {
            let left = self.statement(lhs, errexit, true);
            let right = self.statement(rhs, left, true);
            errexit.merged(left).merged(right)
        } else if let InnerToken::T_Pipeline { commands, .. } = token.inner() {
            commands.iter().fold(errexit, |merged, command| {
                let after = self.statement(command, errexit, true);
                merged.merged(after)
            })
        } else if let InnerToken::T_IfExpression { clauses, elses } = token.inner() {
            self.if_chain(clauses, elses, errexit, ignored)
        } else if let InnerToken::T_WhileExpression { condition, body }
        | InnerToken::T_UntilExpression { condition, body } = token.inner()
        {
            if self.changes_options(token) {
                return Errexit::UndeterminedUntilTheEnd;
            }
            self.statements(&condition.iter().collect::<Vec<_>>(), errexit, true);
            self.statements(&body.iter().collect::<Vec<_>>(), errexit, ignored);
            errexit
        } else if let InnerToken::T_ForIn { body, .. } | InnerToken::T_ForArithmetic { body, .. } =
            token.inner()
        {
            if self.changes_options(token) {
                return Errexit::UndeterminedUntilTheEnd;
            }
            self.statements(&body.iter().collect::<Vec<_>>(), errexit, ignored);
            errexit
        } else if let InnerToken::T_CaseExpression { cases, .. } = token.inner() {
            if self.changes_options(token) {
                return Errexit::UndeterminedUntilTheEnd;
            }
            for (_, _, statements) in cases {
                self.statements(&statements.iter().collect::<Vec<_>>(), errexit, ignored);
            }
            errexit
        } else if let InnerToken::T_Function { .. }
        | InnerToken::T_Condition { .. }
        | InnerToken::T_Arithmetic(_) = token.inner()
        {
            errexit
        } else {
            Errexit::UndeterminedUntilTheEnd
        }
    }

    fn if_chain(
        &mut self,
        clauses: &[(Vec<Token>, Vec<Token>)],
        elses: &[Token],
        errexit: Errexit,
        ignored: bool,
    ) -> Errexit {
        let Some(((condition, body), later_clauses)) = clauses.split_first() else {
            return self.statements(&elses.iter().collect::<Vec<_>>(), errexit, ignored);
        };
        let after_condition = self.statements(&condition.iter().collect::<Vec<_>>(), errexit, true);
        let after_body =
            self.statements(&body.iter().collect::<Vec<_>>(), after_condition, ignored);
        let after_other_branch = self.if_chain(later_clauses, elses, after_condition, ignored);
        after_body.merged(after_other_branch)
    }

    fn changes_options(&self, token: &Token) -> bool {
        let mut changes = false;
        token.visit_preorder(&mut |token: &Token| {
            if let InnerToken::T_SimpleCommand { words, .. } = token.inner()
                && let Some(name) = words.first()
            {
                changes |= literal_text(name).is_none_or(|name| {
                    self.function_names.contains(&name)
                        || COMMANDS_THAT_RUN_UNSEEN_CODE.contains(&name.as_str())
                });
            }
        });
        changes
    }
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;

    fn set_option(name: &str) -> ShellOption {
        ShellOption {
            group: ShellOptionGroup::Set,
            name: name.to_owned(),
            enabled: true,
        }
    }

    fn bash_with_errexit() -> Vec<ShellOption> {
        vec![set_option("errexit")]
    }

    fn reads_in(text: &str) -> Vec<&str> {
        reads_in_dialect(text, ShellDialect::Bash)
    }

    fn reads_in_dialect(text: &str, dialect: ShellDialect) -> Vec<&str> {
        let ExitStatusParameterReadsAfterErrexitCommands::Found(ranges) =
            exit_status_parameter_reads_after_errexit_commands(text, dialect, &bash_with_errexit())
                .unwrap()
        else {
            panic!("the script holds no template");
        };
        ranges.into_iter().map(|range| &text[range]).collect()
    }

    /// The Bash capture of the Go implementation ran these scripts with `-e -o pipefail`. A
    /// script whose status marker never printed exited before the read.
    ///
    /// - [`bash-reference.bash`][script]
    /// - [`bash-reference.txt`][capture]
    ///
    /// [script]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/conformance/scripts/testdata/bash-reference.bash
    /// [capture]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/conformance/scripts/testdata/bash-reference.txt
    #[test]
    fn the_reads_bash_never_reached_after_a_failure_are_found() {
        let recorded = [
            (
                "CHANGED=\"$(exit 7)\"; EXIT_CODE=$?; echo CAPTURED:$EXIT_CODE",
                1,
            ),
            (
                "CHANGED=\"$(exit 7)\" || EXIT_CODE=$?; echo CAPTURED:$EXIT_CODE",
                0,
            ),
            ("set +e; false; status=$?; echo CAPTURED:$status", 0),
            ("false && echo no; status=$?; echo CAPTURED:$status", 0),
            ("if false; then :; fi; status=$?; echo CAPTURED:$status", 0),
            ("trap 'status=$?; echo TRAPPED:$status' ERR; false", 0),
            ("{ false; status=$?; echo CAPTURED:$status; } || :", 0),
            (
                "(set +e; false; status=$?; echo INNER:$status); false; status=$?; echo OUTER:$status",
                1,
            ),
            ("x=$(false; status=$?; echo INNER:$status); echo \"$x\"", 0),
        ];
        for (script, reads) in recorded {
            similar_asserts::assert_eq!(actual: reads_in(script).len(), expected: reads, "{script}");
        }
    }

    #[test]
    fn option_changes_branches_and_unseen_code_decide_errexit() {
        for (script, reads) in [
            ("set +e; set -e; false; status=$?", vec!["$?"]),
            ("set +o errexit; false; status=$?", vec![]),
            ("set -euo pipefail; false; status=${?}", vec!["${?}"]),
            ("set -n; false; status=$?", vec![]),
            ("set -q; false; status=$?", vec![]),
            ("set \"$flags\"; false; status=$?", vec![]),
            ("set -- -e; set +e; false; status=$?", vec![]),
            ("{ set +e; }; false; status=$?", vec![]),
            ("(set +e); false; status=$?", vec!["$?"]),
            ("set +e & false; status=$?", vec!["$?"]),
            ("if test -e a; then set +e; fi; false; status=$?", vec![]),
            (
                "if test -e a; then :; else :; fi; false; status=$?",
                vec!["$?"],
            ),
            (
                "f() { alias set=true; }; f; set -e; false; status=$?",
                vec![],
            ),
            ("for x in a b; do false; status=$?; set +e; done", vec![]),
            ("for x in a b; do false; status=$?; done", vec!["$?"]),
            ("while read -r x; do false; echo \"$?\"; done", vec!["$?"]),
            ("case $x in a) false; echo $?;; esac", vec!["$?"]),
            ("false | true; status=$?", vec![]),
            ("[[ -e a ]]; status=$?", vec![]),
            ("\"$tool\" run; false; status=$?", vec![]),
            ("false; echo '$?' \"$(echo $?)\" <(echo $?)", vec![]),
            ("false; x=1 y=$? echo", vec!["$?"]),
        ] {
            similar_asserts::assert_eq!(actual: reads_in(script), expected: reads, "{script}");
        }
    }

    #[test]
    fn posix_sh_exits_under_errexit_like_bash() {
        similar_asserts::assert_eq!(
            actual: reads_in_dialect("x=$(false); echo \"$?\" ${?}", ShellDialect::Sh),
            expected: ["$?", "${?}"]
        );
    }

    #[test]
    fn shell_command_options_templates_and_parse_failures_decide_whether_the_script_is_analyzed() {
        let without_errexit: Vec<ShellOption> = Vec::new();
        similar_asserts::assert_eq!(
            actual: exit_status_parameter_reads_after_errexit_commands(
                "false; status=$?",
                ShellDialect::Bash,
                &without_errexit
            )
            .unwrap(),
            expected: ExitStatusParameterReadsAfterErrexitCommands::Found(Vec::new())
        );
        let noexec = vec![set_option("errexit"), set_option("noexec")];
        similar_asserts::assert_eq!(
            actual: exit_status_parameter_reads_after_errexit_commands("false; status=$?", ShellDialect::Bash, &noexec)
                .unwrap(),
            expected: ExitStatusParameterReadsAfterErrexitCommands::Found(Vec::new())
        );
        similar_asserts::assert_eq!(
            actual: exit_status_parameter_reads_after_errexit_commands(
                indoc! {r#"
                    false
                    echo '${{ inputs.a }}' $?
                "#},
                ShellDialect::Bash,
                &bash_with_errexit()
            )
            .unwrap(),
            expected: ExitStatusParameterReadsAfterErrexitCommands::HoldsATemplate
        );
        assert!(
            exit_status_parameter_reads_after_errexit_commands(
                "echo \"a",
                ShellDialect::Sh,
                &bash_with_errexit()
            )
            .is_err()
        );
    }

    #[test]
    fn sourced_files_and_called_functions_may_disable_errexit_and_quoted_or_commented_reads_are_text()
     {
        let cases: [(&str, Vec<&str>); 3] = [
            (". ./options.sh; make; echo \"$?\"", vec![]),
            ("f() { set +e; }; f; make; echo \"$?\"", vec![]),
            ("make; echo '$?' # echo $?", vec![]),
        ];
        let actual: Vec<(&str, Vec<&str>)> = cases
            .iter()
            .map(|(script, _)| (*script, reads_in(script)))
            .collect();
        similar_asserts::assert_eq!(actual: actual, expected: cases.to_vec());
    }

    #[test]
    fn only_the_exit_status_parameter_read_right_after_a_command_that_may_fail_is_found() {
        let text = "make; : \"$?\"; true; echo \"$?\"";
        let ExitStatusParameterReadsAfterErrexitCommands::Found(ranges) =
            exit_status_parameter_reads_after_errexit_commands(
                text,
                ShellDialect::Bash,
                &bash_with_errexit(),
            )
            .unwrap()
        else {
            panic!("the script holds no template");
        };
        let reads: Vec<(&str, &str)> = ranges
            .into_iter()
            .map(|range| (&text[..range.start], &text[range]))
            .collect();
        similar_asserts::assert_eq!(actual: reads, expected: [("make; : \"", "$?")]);
    }
}
