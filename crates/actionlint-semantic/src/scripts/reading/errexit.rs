use crate::scripts::variables::ParsedShellScript;
use crate::scripts::variables::byte_range;
use shuck_ast::AssignmentValue;
use shuck_ast::Command;
use shuck_ast::CompoundCommand;
use shuck_ast::SimpleCommand;
use shuck_ast::StmtSeq;
use shuck_ast::StmtTerminator;
use shuck_ast::Word;
use shuck_ast::WordPart;
use shuck_ast::WordPartNode;
use shuck_ast::static_word_text;
use std::collections::BTreeSet;
use std::ops::Range;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Errexit {
    On,
    Off,
    Undetermined,
    UndeterminedUntilEnd,
}

impl Errexit {
    fn merged(self, other: Self) -> Self {
        if self == other {
            self
        } else if self == Self::UndeterminedUntilEnd || other == Self::UndeterminedUntilEnd {
            Self::UndeterminedUntilEnd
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
const COMMANDS_THAT_CAN_CHANGE_ERREXIT: [&str; 9] = [
    "set", "eval", ".", "source", "trap", "alias", "enable", "builtin", "command",
];

/// The `set` options follow the short flags of Bash. `n` stops the commands after it.
///
/// - [`set` in the Bash manual][bash-set]
///
/// [bash-set]: https://www.gnu.org/software/bash/manual/html_node/The-Set-Builtin.html
fn errexit_after_set(arguments: &[Word], source: &str, errexit: Errexit) -> Errexit {
    const SHORT_FLAGS: &str = "abBCeEfhHkmnptTuvxP";
    let Some(values) = arguments
        .iter()
        .map(|word| static_word_text(word, source).map(|name| name.into_owned()))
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
                        return Errexit::UndeterminedUntilEnd;
                    }
                    Some(_) | None => {}
                },
                'e' => errexit = if enables { Errexit::On } else { Errexit::Off },
                'n' | 't' if enables => return Errexit::UndeterminedUntilEnd,
                known if SHORT_FLAGS.contains(known) => {}
                _ => return Errexit::Undetermined,
            }
        }
    }
    errexit
}

#[derive(Default)]
pub(super) struct ShellFlow {
    pub failure_exits: BTreeSet<usize>,
    pub reads: Vec<Range<usize>>,
}

pub(super) fn analyze(script: &ParsedShellScript, enabled: bool) -> ShellFlow {
    let mut flow = ShellFlow::default();
    let state = if enabled { Errexit::On } else { Errexit::Off };
    flow.sequence(script, &script.parsed.file.body, state, false);
    flow
}

fn parts_of(command: &SimpleCommand) -> impl Iterator<Item = &WordPartNode> {
    command
        .assignments
        .iter()
        .filter_map(|assignment| {
            if let AssignmentValue::Scalar(word) = &assignment.value {
                Some(word)
            } else {
                None
            }
        })
        .chain([&command.name])
        .chain(&command.args)
        .flat_map(|word| &word.parts)
}

fn visit_parts(part: &WordPartNode, visit: &mut impl FnMut(&WordPartNode)) {
    visit(part);
    if let WordPart::DoubleQuoted { parts, .. } = &part.kind {
        for nested in parts {
            visit_parts(nested, visit);
        }
    }
}

impl ShellFlow {
    fn sequence(
        &mut self,
        script: &ParsedShellScript,
        seq: &StmtSeq,
        mut state: Errexit,
        ignored: bool,
    ) -> Errexit {
        let mut after_fallible = false;
        for statement in &seq.stmts {
            let background = matches!(statement.terminator, Some(StmtTerminator::Background(_)));
            let checked = ignored || statement.negated || background;
            let previous = state;
            if let Command::Simple(command) = &statement.command {
                let name = static_word_text(&command.name, &script.source);
                let mut substitution = false;
                for part in parts_of(command) {
                    visit_parts(part, &mut |part| {
                        if matches!(part.kind, WordPart::CommandSubstitution { .. }) {
                            substitution = true;
                        }
                        if after_fallible && state == Errexit::On && !ignored {
                            let range = byte_range(part.span);
                            if matches!(part.kind, WordPart::Variable(_) | WordPart::Parameter(_))
                                && matches!(&script.source[range.clone()], "$?" | "${?}")
                            {
                                self.reads.push(range);
                            }
                        }
                    });
                }
                let fallible = match name.as_deref() {
                    Some("") => substitution,
                    Some(":" | "true" | "set" | "trap") => false,
                    _ => true,
                };
                if !checked && state != Errexit::Off && fallible {
                    self.failure_exits.insert(command.span.start.offset());
                }
                if !background && state != Errexit::UndeterminedUntilEnd {
                    state = match name.as_deref() {
                        Some("set") => errexit_after_set(&command.args, &script.source, state),
                        Some(name)
                            if !script.function_names.contains(name)
                                && !COMMANDS_THAT_CAN_CHANGE_ERREXIT.contains(&name) =>
                        {
                            state
                        }
                        _ => Errexit::UndeterminedUntilEnd,
                    };
                }
                after_fallible = fallible && !checked;
                continue;
            }
            after_fallible = false;
            if let Command::Compound(command) = &statement.command {
                match command {
                    CompoundCommand::BraceGroup(body) => {
                        state = self.sequence(script, body, state, checked)
                    }
                    CompoundCommand::Subshell(body) => {
                        self.sequence(script, body, state, checked);
                    }
                    CompoundCommand::If(branches) => {
                        let mut next = self.sequence(script, &branches.condition, state, true);
                        let mut merged =
                            self.sequence(script, &branches.then_branch, next, checked);
                        for (cond, body) in &branches.elif_branches {
                            next = self.sequence(script, cond, next, true);
                            merged = merged.merged(self.sequence(script, body, next, checked));
                        }
                        if let Some(other) = &branches.else_branch {
                            next = self.sequence(script, other, next, checked);
                        }
                        state = merged.merged(next);
                    }
                    CompoundCommand::For(_)
                    | CompoundCommand::Repeat(_)
                    | CompoundCommand::Foreach(_)
                    | CompoundCommand::ArithmeticFor(_)
                    | CompoundCommand::While(_)
                    | CompoundCommand::Until(_)
                    | CompoundCommand::Case(_)
                    | CompoundCommand::Select(_)
                    | CompoundCommand::Arithmetic(_)
                    | CompoundCommand::Time(_)
                    | CompoundCommand::Conditional(_)
                    | CompoundCommand::Coproc(_)
                    | CompoundCommand::Always(_) => {
                        let sequences = super::posix_shell::sequences_of(command);
                        if !sequences.is_empty()
                            && may_change_options(script, byte_range(statement.span))
                        {
                            state = Errexit::UndeterminedUntilEnd;
                        } else {
                            for body in sequences {
                                self.sequence(script, body, state, checked);
                            }
                        }
                    }
                }
            } else if matches!(statement.command, Command::Binary(_))
                && may_change_options(script, byte_range(statement.span))
            {
                state = Errexit::UndeterminedUntilEnd;
            }
            if background {
                state = previous;
            }
        }
        state
    }
}

fn may_change_options(script: &ParsedShellScript, range: Range<usize>) -> bool {
    script
        .commands
        .iter()
        .filter(|cmd| range.contains(&cmd.byte_range.start))
        .any(|cmd| {
            cmd.words.first().is_some_and(|word| {
                word.static_text.as_deref().is_none_or(|name| {
                    script.function_names.contains(name)
                        || COMMANDS_THAT_CAN_CHANGE_ERREXIT.contains(&name)
                })
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scripts::variables::parse_shell_script;
    use crate::shells::ShellDialect;
    use crate::shells::ShellOptionGroup;
    use crate::shells::ShellOptionSetting as ShellOption;
    use crate::shells::ShellOptionState;
    fn exit_status_parameter_reads_after_errexit_commands(
        text: &str,
        dialect: ShellDialect,
        options: &[ShellOption],
    ) -> Result<Vec<Range<usize>>, crate::scripts::RunScriptReadingFailure> {
        let script = parse_shell_script(text, dialect)?;
        let options = crate::shells::ShellCommandOptions::from_invocation_settings(options);
        if options.stop_the_script_commands() {
            return Ok(Vec::new());
        }
        Ok(analyze(&script, options.exits_on_failure()).reads)
    }

    fn set_option(name: &'static str) -> ShellOption {
        ShellOption {
            group: ShellOptionGroup::Set,
            name,
            state: ShellOptionState::Enabled,
        }
    }

    fn bash_with_errexit() -> Vec<ShellOption> {
        vec![set_option("errexit")]
    }

    fn reads_in(text: &str) -> Vec<&str> {
        reads_in_dialect(text, ShellDialect::Bash)
    }

    fn reads_in_dialect(text: &str, dialect: ShellDialect) -> Vec<&str> {
        exit_status_parameter_reads_after_errexit_commands(text, dialect, &bash_with_errexit())
            .unwrap()
            .into_iter()
            .map(|range| &text[range])
            .collect()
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
    fn analysis_finds_reads_unreachable_after_failure() {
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
    fn shell_command_options_and_parse_failures_decide_analysis() {
        let without_errexit: Vec<ShellOption> = Vec::new();
        similar_asserts::assert_eq!(
            actual: exit_status_parameter_reads_after_errexit_commands(
                "false; status=$?",
                ShellDialect::Bash,
                &without_errexit
            )
            .unwrap(),
            expected: Vec::<Range<usize>>::new()
        );
        let noexec = vec![set_option("errexit"), set_option("noexec")];
        similar_asserts::assert_eq!(
            actual: exit_status_parameter_reads_after_errexit_commands("false; status=$?", ShellDialect::Bash, &noexec)
                .unwrap(),
            expected: Vec::<Range<usize>>::new()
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
    fn analysis_finds_only_status_reads_right_after_fallible_commands() {
        let text = "make; : \"$?\"; true; echo \"$?\"";
        let reads: Vec<(&str, &str)> = exit_status_parameter_reads_after_errexit_commands(
            text,
            ShellDialect::Bash,
            &bash_with_errexit(),
        )
        .unwrap()
        .into_iter()
        .map(|range| (&text[..range.start], &text[range]))
        .collect();
        similar_asserts::assert_eq!(actual: reads, expected: [("make; : \"", "$?")]);
    }
}
