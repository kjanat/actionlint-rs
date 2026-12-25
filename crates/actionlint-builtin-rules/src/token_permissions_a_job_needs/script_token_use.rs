use std::collections::BTreeSet;
use std::ops::Range;

use actionlint_github_actions_expressions::syntax::{parse_expression, scan_template_expressions};
use actionlint_run_script_reading::{
    ShellCommand, ShellCommandInput, ShellCommandWord, ShellCommands,
};
use actionlint_workflow_documents::model::PermissionScope;

use crate::permission_levels::AccessRank;
use crate::token_permissions_a_job_needs::commands_that_can_run_git_push::{
    CommandsThatCanRunGitPush, ScriptShellFamily, code_can_run_git_push,
};
use crate::token_permissions_a_job_needs::github_command_line_permissions::{
    ReadingOfTheChecks, permissions_of_a_github_command_option, permissions_of_github_command,
    permissions_to_read_the_checks_of_a_pull_request, reading_of_the_checks,
};
use crate::token_permissions_a_job_needs::job_token_holders::{
    JobTokenHolders, OutputWithTheJobToken, REPOSITORY_VARIABLE_OF_THE_GITHUB_COMMAND_LINE,
};
use crate::token_permissions_a_job_needs::{
    ContainerRegistryLogin, CredentialsOfAJob, GitCredentials, TokenPermissionsAJobNeeds,
    TokenUseWithoutAKnownNeed, UseOfAFileWithTheJobToken, VariableForLaterSteps,
};

/// `gh` reads the first of these variables that is set.
///
/// - [`gh help environment`][gh-environment]
///
/// [gh-environment]: https://cli.github.com/manual/gh_help_environment
const TOKEN_VARIABLES_OF_THE_GITHUB_COMMAND_LINE: [&str; 2] = ["GH_TOKEN", "GITHUB_TOKEN"];

/// `actions/setup-node` writes an `.npmrc` that reads the token of the package registry from this
/// variable.
///
/// - [`docs/advanced-usage.md`, lines 457 to 464][node-auth-token]
///
/// [node-auth-token]: https://github.com/actions/setup-node/blob/ebcb37d84df9ac7f6d8499870d7b519060d3c7f1/docs/advanced-usage.md#L457-L464
const TOKEN_VARIABLE_OF_THE_NODE_PACKAGE_REGISTRY: &str = "NODE_AUTH_TOKEN";

/// A step asks for an OpenID Connect token with the address and the token in these variables.
///
/// - [OpenID Connect reference][request-variables]
///
/// [request-variables]: https://docs.github.com/en/actions/reference/security/oidc#methods-for-requesting-the-oidc-token
const PREFIX_OF_THE_OPEN_ID_CONNECT_REQUEST_VARIABLES: &str = "ACTIONS_ID_TOKEN_REQUEST_";

/// These programs send no variable of their environment to GitHub and run no code of a repository.
const PROGRAMS_WITHOUT_USE_OF_THE_ENVIRONMENT_OR_THE_REPOSITORY: &[&str] = &[
    ":",
    "[",
    "apt",
    "apt-get",
    "awk",
    "base64",
    "basename",
    "break",
    "cat",
    "cd",
    "chmod",
    "cmp",
    "continue",
    "cp",
    "curl",
    "cut",
    "date",
    "declare",
    "df",
    "diff",
    "dirname",
    "dpkg",
    "dpkg-deb",
    "du",
    "echo",
    "exit",
    "export",
    "false",
    "file",
    "find",
    "grep",
    "gunzip",
    "gzip",
    "head",
    "jq",
    "let",
    "ln",
    "local",
    "ls",
    "md5sum",
    "mkdir",
    "mktemp",
    "mv",
    "nproc",
    "openssl",
    "popd",
    "printenv",
    "printf",
    "pushd",
    "pwd",
    "read",
    "readarray",
    "readonly",
    "realpath",
    "return",
    "rm",
    "rmdir",
    "sed",
    "seq",
    "set",
    "sha256sum",
    "sha512sum",
    "shasum",
    "shift",
    "shopt",
    "sleep",
    "sort",
    "stat",
    "tail",
    "tar",
    "tee",
    "test",
    "touch",
    "tr",
    "true",
    "type",
    "typeset",
    "umask",
    "uname",
    "uniq",
    "unset",
    "unzip",
    "wait",
    "wc",
    "wget",
    "which",
    "yq",
    "zip",
];

/// These programs print text from their arguments, their input or the files that they name.
const PROGRAMS_THAT_PRINT_THEIR_INPUT: &[&str] = &[
    "awk", "base64", "cat", "cut", "echo", "grep", "head", "jq", "openssl", "printf", "sed",
    "sort", "tail", "tee", "tr", "uniq", "yq",
];

/// These programs send their arguments, their input or a file that they name over the network.
const PROGRAMS_THAT_SEND_THEIR_INPUT: &[&str] = &["curl", "wget"];

const FILES_OF_THE_RUNNER_WITHOUT_A_READER_IN_THE_JOB: &[&str] =
    &["GITHUB_PATH", "GITHUB_STATE", "GITHUB_STEP_SUMMARY"];

/// `npm`, `pnpm` and `yarn` read the token of the package registry from these files.
const CONFIGURATION_FILES_OF_NODE_PACKAGE_MANAGERS: &[&str] = &[".npmrc", ".yarnrc", ".yarnrc.yml"];

/// `git` reads the password of a remote repository from these files.
///
/// - `.git-credentials`: [git-credential-store][store]
/// - `.netrc`: [gitcredentials][netrc]
///
/// [store]: https://git-scm.com/docs/git-credential-store#FILES
/// [netrc]: https://git-scm.com/docs/gitcredentials
const FILES_WITH_GIT_CREDENTIALS: &[&str] = &[".git-credentials", ".netrc", "_netrc"];

const PROGRAMS_THAT_RUN_A_SCRIPT_FILE: &[&str] = &[
    "bash", "bun", "deno", "node", "perl", "pwsh", "python", "python3", "ruby", "sh", "zsh",
];

/// Clients of container registries, with the words of the commands that write to one.
const REGISTRY_CLIENTS: &[(&str, &[&str])] = &[
    ("buildah", &["push"]),
    ("cosign", &["attach", "attest", "copy", "sign", "upload"]),
    (
        "crane",
        &["append", "copy", "cp", "delete", "mutate", "push", "tag"],
    ),
    ("helm", &["push"]),
    ("oras", &["attach", "copy", "cp", "delete", "push", "tag"]),
    ("regctl", &["copy", "cp", "delete", "import", "mod", "put"]),
    ("skopeo", &["copy", "delete", "sync"]),
];

const WORDS_OF_COMMANDS_THAT_READ_A_REGISTRY: &[&str] = &[
    "digest", "discover", "fetch", "inspect", "ls", "manifest", "pull", "verify",
];

/// The commands of a script when a reader understands its shell, or else the name of the shell.
pub(crate) enum CommandsOfAScript {
    Read(ShellCommands),
    Unread { shell: String },
}

pub(crate) struct ScriptTokenUse<'step> {
    script: &'step str,
    commands: &'step ShellCommands,
    holders: JobTokenHolders,
    /// The variables of the script that hold the job token, without `export`.
    script_variables: BTreeSet<String>,
    token_templates: Vec<Range<usize>>,
    credentials: &'step mut CredentialsOfAJob,
    needs: &'step mut TokenPermissionsAJobNeeds,
    outputs: BTreeSet<OutputWithTheJobToken>,
}

/// The variables that a command sets for itself, and whether each holds the job token.
type AssignedVariables<'step> = Vec<(&'step str, bool)>;

/// Reads the script and returns the outputs of the step that hold the job token.
pub(crate) fn read_script_token_use(
    script: &str,
    commands: CommandsOfAScript,
    holders: JobTokenHolders,
    credentials: &mut CredentialsOfAJob,
    needs: &mut TokenPermissionsAJobNeeds,
) -> BTreeSet<OutputWithTheJobToken> {
    let (commands, shell_without_a_reader) = match commands {
        CommandsOfAScript::Read(commands) => (commands, None),
        CommandsOfAScript::Unread { shell } => (ShellCommands::default(), Some(shell)),
    };
    let token_templates = scan_template_expressions(script)
        .terminated_expressions
        .into_iter()
        .filter(|template| {
            let inner =
                template.inner_span.start().to_usize()..template.inner_span.end().to_usize();
            script
                .get(inner)
                .is_some_and(|text| holders.reaches(&parse_expression(text).expression))
        })
        .map(|template| {
            template.delimited_span.start().to_usize()..template.delimited_span.end().to_usize()
        })
        .collect();
    let mut token_use = ScriptTokenUse {
        script,
        commands: &commands,
        holders,
        script_variables: BTreeSet::new(),
        token_templates,
        credentials,
        needs,
        outputs: BTreeSet::new(),
    };
    if script.contains(PREFIX_OF_THE_OPEN_ID_CONNECT_REQUEST_VARIABLES) {
        token_use
            .needs
            .add(PermissionScope::IdToken, AccessRank::Write);
    }
    match shell_without_a_reader {
        Some(shell) => token_use.read_script_without_a_reader(shell),
        None => {
            for command in &commands.commands {
                token_use.read_command(command);
                token_use.follow_the_output_of(command);
            }
        }
    }
    token_use.outputs
}

impl<'step> ScriptTokenUse<'step> {
    fn read_script_without_a_reader(&mut self, shell: String) {
        let pushes = runs_git_push_in_some_line(self.script);
        if pushes {
            self.credentials.push_with_git(self.needs);
        }
        let receives_the_job_token = self.the_environment_holds_the_job_token()
            || !self.token_templates.is_empty()
            || self.credentials.other_programs_find_the_job_token();
        let can_push = if matches!(shell.as_str(), "python" | "node") {
            code_can_run_git_push(self.script)
        } else {
            CommandsThatCanRunGitPush {
                function_names: &self.commands.function_names,
            }
            .shell_text_can_push(self.script, ScriptShellFamily::Other)
        };
        let script = TokenUseWithoutAKnownNeed::ScriptInShell(shell);
        if receives_the_job_token {
            self.needs.add_unknown(script);
        } else if !pushes && can_push {
            self.credentials
                .note_a_possible_git_push(self.needs, script);
        }
        if self.mentions_the_job_token(0..self.script.len()) {
            if self.script.contains("GITHUB_OUTPUT") {
                self.outputs
                    .insert(OutputWithTheJobToken::WithoutAKnownName);
            }
            if self.script.contains("GITHUB_ENV") {
                self.credentials
                    .variables_for_later_steps
                    .insert(VariableForLaterSteps::WithoutAKnownName);
            }
        }
    }

    fn the_environment_holds_the_job_token(&self) -> bool {
        self.holders.variables_with_the_job_token().next().is_some()
    }

    fn text_of(&self, range: Range<usize>) -> &'step str {
        self.script.get(range).unwrap_or_default()
    }

    /// The static text of a word, or the word as it is written.
    fn text_of_word<'word>(&self, word: &'word ShellCommandWord) -> &'word str
    where
        'step: 'word,
    {
        match &word.static_text {
            Some(text) => text,
            None => self.text_of(word.byte_range.clone()),
        }
    }

    fn places_of_the_job_token(&self, range: Range<usize>) -> Vec<usize> {
        let text = self.text_of(range.clone());
        let templates = self
            .token_templates
            .iter()
            .filter(|template| template.start < range.end && range.start < template.end)
            .map(|template| template.start);
        let variables = self
            .holders
            .variables_with_the_job_token()
            .chain(self.script_variables.iter().map(String::as_str))
            .flat_map(|name| expansions_of_the_variable(text, name))
            .map(|start| range.start + start);
        let files = text
            .match_indices("$(<")
            .filter(|(start, opening)| {
                let file = text[start + opening.len()..].split(')').next();
                file.is_some_and(|file| {
                    self.credentials
                        .files_with_the_job_token
                        .contains_key(file.trim())
                })
            })
            .map(|(start, _)| range.start + start);
        templates.chain(variables).chain(files).collect()
    }

    fn mentions_the_job_token(&self, range: Range<usize>) -> bool {
        !self.places_of_the_job_token(range).is_empty()
    }

    /// Whether the text of a word holds the job token. Of a substitution such as
    /// `$(curl --user "x:$TOKEN" https://example.com)` only the output counts.
    fn gives_the_job_token(&self, word: Range<usize>) -> bool {
        let substituted = self.commands.commands_in_the_substitutions_of(&word);
        self.places_of_the_job_token(word).iter().any(|place| {
            !substituted
                .iter()
                .any(|command| command.byte_range.contains(place))
        }) || substituted
            .into_iter()
            .any(|command| self.prints_the_job_token(command))
    }

    fn a_word_gives_the_job_token(&self, words: &[ShellCommandWord]) -> bool {
        words
            .iter()
            .any(|word| self.gives_the_job_token(word.byte_range.clone()))
    }

    fn names_a_file_with_the_job_token(&self, words: &[ShellCommandWord]) -> bool {
        let files = &self.credentials.files_with_the_job_token;
        !files.is_empty()
            && words.iter().any(|word| {
                self.text_of_word(word)
                    .split(['=', '@', ',', '"', '\''])
                    .any(|part| files.contains_key(part))
            })
    }

    fn input_gives_the_job_token(&self, command: &ShellCommand) -> bool {
        command.standard_input.iter().any(|input| match input {
            ShellCommandInput::Pipe {
                byte_range_of_the_printing_commands,
            } => self
                .commands
                .commands_directly_in(byte_range_of_the_printing_commands)
                .into_iter()
                .any(|command| self.prints_the_job_token(command)),
            ShellCommandInput::Text {
                byte_range,
                expands_variables: true,
            } => self.gives_the_job_token(byte_range.clone()),
            ShellCommandInput::Text {
                byte_range,
                expands_variables: false,
            } => self
                .token_templates
                .iter()
                .any(|template| byte_range.contains(&template.start)),
            ShellCommandInput::File(file) => {
                self.names_a_file_with_the_job_token(std::slice::from_ref(file))
                    || self.gives_the_job_token(file.byte_range.clone())
            }
        })
    }

    fn assigned_variables(&self, command: &'step ShellCommand) -> AssignedVariables<'step> {
        command
            .assignments
            .iter()
            .map(|assignment| {
                (
                    assignment.name.as_str(),
                    self.gives_the_job_token(assignment.byte_range.clone()),
                )
            })
            .collect()
    }

    fn prints_the_job_token(&self, command: &'step ShellCommand) -> bool {
        let Some((first_word, arguments)) = command.words.split_first() else {
            return false;
        };
        let Some(name) = &first_word.static_text else {
            return false;
        };
        let first_arguments: Vec<Option<&str>> = arguments
            .iter()
            .take(2)
            .map(|word| word.static_text.as_deref())
            .collect();
        match program_of_a_command_name(name) {
            "gh" => {
                first_arguments == [Some("auth"), Some("token")]
                    && self
                        .github_command_line_holds_the_job_token(&self.assigned_variables(command))
            }
            "printenv" | "env" if arguments.is_empty() => {
                self.the_environment_holds_the_job_token()
            }
            "printenv" => arguments.iter().any(|variable| {
                self.holders
                    .variable_holds_the_job_token(self.text_of_word(variable))
                    == Some(true)
            }),
            program
                if PROGRAMS_THAT_PRINT_THEIR_INPUT.contains(&program)
                    || self.commands.function_names.contains(name) =>
            {
                self.a_word_gives_the_job_token(arguments)
                    || self.names_a_file_with_the_job_token(arguments)
                    || self.input_gives_the_job_token(command)
            }
            _ => false,
        }
    }

    /// Remembers the files, the outputs and the variables of later steps that receive the token.
    fn follow_the_output_of(&mut self, command: &'step ShellCommand) {
        let program = command
            .words
            .first()
            .and_then(|word| word.static_text.as_deref())
            .map(program_of_a_command_name)
            .unwrap_or_default();
        let arguments = command.words.get(1..).unwrap_or_default();
        let is_an_operand = |word: &&ShellCommandWord| !self.text_of_word(word).starts_with('-');
        let changes_a_file_in_place = matches!(program, "sed" | "yq")
            && arguments.iter().any(|word| {
                let text = self.text_of_word(word);
                text.starts_with("-i") || text.starts_with("--in-place")
            });
        let named_files: Vec<&ShellCommandWord> = match program {
            "tee" => arguments.iter().filter(is_an_operand).collect(),
            _ if changes_a_file_in_place => {
                arguments.iter().filter(is_an_operand).skip(1).collect()
            }
            _ => Vec::new(),
        };
        if (command.output_files.is_empty() && named_files.is_empty())
            || !self.prints_the_job_token(command)
        {
            return;
        }
        let record = self.name_of_the_record(program, arguments);
        let written: Vec<String> = command
            .output_files
            .iter()
            .chain(named_files)
            .map(|file| self.text_of_word(file).replace(['"', '\''], ""))
            .collect();
        for file in written {
            self.follow_a_file_with_the_job_token(file, record.as_deref());
        }
    }

    /// The `name` of `echo "name=$TOKEN"`.
    fn name_of_the_record(&self, program: &str, arguments: &[ShellCommandWord]) -> Option<String> {
        if !matches!(program, "echo" | "printf") {
            return None;
        }
        let record = arguments
            .iter()
            .map(|word| self.text_of(word.byte_range.clone()))
            .find(|text| !text.starts_with('-'))?
            .trim_start_matches(['"', '\'']);
        let (name, value) = record.split_once('=')?;
        let is_a_name = !name.is_empty()
            && name.chars().all(|character| {
                matches!(character, '_' | '-') || character.is_ascii_alphanumeric()
            });
        let is_one_line = !value.contains('\n') && !value.contains("\\n");
        (is_a_name && is_one_line).then(|| name.to_owned())
    }

    fn follow_a_file_with_the_job_token(&mut self, file: String, record: Option<&str>) {
        if file.contains("GITHUB_OUTPUT") {
            self.outputs.insert(
                record.map_or(OutputWithTheJobToken::WithoutAKnownName, |name| {
                    OutputWithTheJobToken::Named(name.to_ascii_lowercase())
                }),
            );
        } else if file.contains("GITHUB_ENV") {
            self.credentials.variables_for_later_steps.insert(
                record.map_or(VariableForLaterSteps::WithoutAKnownName, |name| {
                    VariableForLaterSteps::Named(name.to_owned())
                }),
            );
        } else if !file.starts_with("/dev/")
            && !FILES_OF_THE_RUNNER_WITHOUT_A_READER_IN_THE_JOB
                .iter()
                .any(|variable| file.contains(variable))
        {
            let holds_git_credentials = FILES_WITH_GIT_CREDENTIALS.contains(&name_of_a_file(&file));
            if holds_git_credentials {
                self.credentials.git = GitCredentials::JobTokenForTheOwnRepository;
                self.needs.add(PermissionScope::Contents, AccessRank::Read);
            }
            self.credentials
                .files_with_the_job_token
                .insert(file, UseOfAFileWithTheJobToken::NotSeen);
        }
    }

    /// The files of these names hold credentials for a program that finds them by itself.
    fn use_the_files_named(&mut self, names: &[&str]) -> bool {
        let mut found = false;
        for (file, file_use) in &mut self.credentials.files_with_the_job_token {
            if names.contains(&name_of_a_file(file)) {
                *file_use = UseOfAFileWithTheJobToken::ByAKnownCommand;
                found = true;
            }
        }
        found
    }

    /// Marks the files that the command reads, or that a command before its pipe prints.
    fn use_the_files_in_the_input_of(&mut self, command: &ShellCommand) {
        let mut read: Vec<&ShellCommandWord> = Vec::new();
        for input in &command.standard_input {
            match input {
                ShellCommandInput::File(file) => read.push(file),
                ShellCommandInput::Pipe {
                    byte_range_of_the_printing_commands,
                } => read.extend(
                    self.commands
                        .commands_directly_in(byte_range_of_the_printing_commands)
                        .into_iter()
                        .flat_map(|printing| {
                            let files =
                                printing
                                    .standard_input
                                    .iter()
                                    .filter_map(|input| match input {
                                        ShellCommandInput::File(file) => Some(file),
                                        ShellCommandInput::Pipe { .. }
                                        | ShellCommandInput::Text { .. } => None,
                                    });
                            printing.words.iter().chain(files)
                        }),
                ),
                ShellCommandInput::Text { .. } => {}
            }
        }
        let read: Vec<&str> = read
            .into_iter()
            .map(|word| self.text_of_word(word).trim_matches(['"', '\'']))
            .collect();
        for file in read {
            if let Some(file_use) = self.credentials.files_with_the_job_token.get_mut(file) {
                *file_use = UseOfAFileWithTheJobToken::ByAKnownCommand;
            }
        }
    }

    fn texts_of<'word>(&self, words: &'word [ShellCommandWord]) -> Vec<&'word str>
    where
        'step: 'word,
    {
        words.iter().map(|word| self.text_of_word(word)).collect()
    }

    fn command_that_can_push<'word>(
        &self,
        command: &'word ShellCommand,
    ) -> Option<TokenUseWithoutAKnownNeed>
    where
        'step: 'word,
    {
        let words = self.texts_of(&command.words);
        let input_text = command.standard_input.iter().find_map(|input| match input {
            ShellCommandInput::Text { byte_range, .. } => Some(self.text_of(byte_range.clone())),
            ShellCommandInput::Pipe { .. } | ShellCommandInput::File(_) => None,
        });
        let pushing = CommandsThatCanRunGitPush {
            function_names: &self.commands.function_names,
        }
        .pushing_command(&words, input_text)?;
        let (name, arguments) = pushing.split_first()?;
        let written = if name.contains('$') {
            name.replace('"', "")
        } else {
            name_with_operands(name, arguments)
        };
        Some(TokenUseWithoutAKnownNeed::Command(written))
    }

    fn note_when_it_can_push(&mut self, command: &ShellCommand) {
        if let Some(pushing) = self.command_that_can_push(command) {
            self.credentials
                .note_a_possible_git_push(self.needs, pushing);
        }
    }

    fn read_command(&mut self, command: &'step ShellCommand) {
        let assigned = self.assigned_variables(command);
        for assignment in &command.assignments {
            if assignment.name == REPOSITORY_VARIABLE_OF_THE_GITHUB_COMMAND_LINE
                && command
                    .words
                    .first()
                    .is_none_or(|word| word.static_text.as_deref() == Some("export"))
            {
                self.holders
                    .set_repository_of_the_github_command_line(names_the_own_repository(
                        self.text_of(assignment.byte_range.clone()),
                    ));
            }
        }
        let Some((first_word, arguments)) = command.words.split_first() else {
            for (variable, holds_the_job_token) in assigned {
                self.assign(variable, holds_the_job_token);
            }
            return;
        };
        let input_gives_the_job_token = self.input_gives_the_job_token(command);
        let receives_the_job_token = input_gives_the_job_token
            || self.a_word_gives_the_job_token(arguments)
            || self.names_a_file_with_the_job_token(arguments);
        let Some(name) = &first_word.static_text else {
            if self.the_environment_holds_the_job_token()
                || assigned.iter().any(|(_, holds)| *holds)
                || self.credentials.other_programs_find_the_job_token()
                || receives_the_job_token
            {
                self.needs.add_unknown(TokenUseWithoutAKnownNeed::Command(
                    self.text_of(first_word.byte_range.clone()).replace('"', ""),
                ));
            } else {
                self.note_when_it_can_push(command);
            }
            return;
        };
        let program = program_of_a_command_name(name);
        match program {
            "export" | "declare" | "typeset" => {
                for (variable, holds_the_job_token) in assigned {
                    self.assign(variable, holds_the_job_token);
                    self.holders.set_variable(variable, holds_the_job_token);
                }
                for variable in arguments {
                    let name = self.text_of_word(variable);
                    if self.script_variables.contains(name) {
                        self.holders.set_variable(name, true);
                    }
                }
                return;
            }
            "local" | "readonly" => {
                for (variable, holds_the_job_token) in assigned {
                    self.assign(variable, holds_the_job_token);
                }
                return;
            }
            "read" | "mapfile" | "readarray" => {
                if input_gives_the_job_token {
                    for variable in arguments
                        .iter()
                        .filter_map(|word| word.static_text.as_deref())
                    {
                        self.assign(variable, true);
                    }
                }
                return;
            }
            _ if self.commands.function_names.contains(name) => {
                if receives_the_job_token {
                    self.needs
                        .add_unknown(TokenUseWithoutAKnownNeed::Command(name.clone()));
                }
                return;
            }
            _ => {}
        }
        match program {
            "gh" => self.read_github_command(&assigned, command, arguments),
            "git" => {
                self.read_git_command(arguments, input_gives_the_job_token);
            }
            "docker" | "podman" | "nerdctl" => {
                self.read_docker_command(program, &assigned, command, arguments);
            }
            "npm" | "pnpm" | "yarn" | "bun" => {
                self.read_node_package_command(program, &assigned, command, arguments);
            }
            _ if self.is_read_as_a_registry_client(program, command, arguments) => {}
            _ => {
                let runs_other_code = self.runs_code_outside_the_script(program, arguments);
                let through_the_environment = runs_other_code
                    && (self.the_environment_holds_the_job_token()
                        || assigned.iter().any(|(_, holds)| *holds));
                let leaves_the_script =
                    runs_other_code || PROGRAMS_THAT_SEND_THEIR_INPUT.contains(&program);
                let pushing = self.command_that_can_push(command);
                let through_credentials =
                    pushing.is_some() && self.credentials.other_programs_find_the_job_token();
                if through_the_environment
                    || through_credentials
                    || leaves_the_script && receives_the_job_token
                {
                    let written = if runs_other_code {
                        name_with_operands(name, &self.texts_of(arguments))
                    } else {
                        name.clone()
                    };
                    self.needs
                        .add_unknown(TokenUseWithoutAKnownNeed::Command(written));
                } else if let Some(pushing) = pushing {
                    self.credentials
                        .note_a_possible_git_push(self.needs, pushing);
                }
            }
        }
    }

    fn runs_code_outside_the_script(&self, program: &str, arguments: &[ShellCommandWord]) -> bool {
        let is_known_and_harmless = |program: &str| {
            PROGRAMS_WITHOUT_USE_OF_THE_ENVIRONMENT_OR_THE_REPOSITORY.contains(&program)
        };
        match program {
            "command" => !matches!(
                arguments
                    .first()
                    .and_then(|word| word.static_text.as_deref()),
                Some("-v" | "-V")
            ),
            "trap" => arguments
                .first()
                .map(|action| self.text_of(action.byte_range.clone()))
                .into_iter()
                .flat_map(|action| {
                    action
                        .trim_matches(['"', '\''])
                        .split([';', '&', '|', '\n'])
                })
                .filter_map(|command| command.split_whitespace().next())
                .any(|program| {
                    !program.starts_with('-')
                        && !is_known_and_harmless(program)
                        && !self.commands.function_names.contains(program)
                }),
            _ => !is_known_and_harmless(program),
        }
    }

    fn environment_of_the_command(&self, assigned: &[(&str, bool)]) -> JobTokenHolders {
        let mut environment = self.holders.clone();
        for (variable, holds_the_job_token) in assigned {
            environment.set_variable(variable, *holds_the_job_token);
        }
        environment
    }

    fn assign(&mut self, variable: &str, holds_the_job_token: bool) {
        if holds_the_job_token {
            self.script_variables.insert(variable.to_owned());
        } else {
            self.script_variables.remove(variable);
        }
        if self
            .holders
            .variable_holds_the_job_token(variable)
            .is_some()
        {
            self.holders.set_variable(variable, holds_the_job_token);
        }
    }

    fn github_command_line_holds_the_job_token(&self, assigned: &[(&str, bool)]) -> bool {
        let assigned_or_inherited = |variable: &str| {
            assigned
                .iter()
                .find(|(name, _)| *name == variable)
                .map(|(_, holds_the_job_token)| *holds_the_job_token)
                .or_else(|| self.holders.variable_holds_the_job_token(variable))
        };
        TOKEN_VARIABLES_OF_THE_GITHUB_COMMAND_LINE
            .into_iter()
            .find_map(assigned_or_inherited)
            .unwrap_or(self.credentials.github_command_line_is_logged_in)
    }

    fn read_github_command(
        &mut self,
        assigned: &[(&str, bool)],
        command: &'step ShellCommand,
        arguments: &'step [ShellCommandWord],
    ) {
        let holds_the_job_token = self.github_command_line_holds_the_job_token(assigned);
        let words: Vec<Option<&str>> = arguments
            .iter()
            .take(2)
            .map(|word| word.static_text.as_deref())
            .collect();
        if let [Some("auth"), Some("login" | "setup-git")] = words.as_slice() {
            let logs_in = holds_the_job_token
                || self.input_gives_the_job_token(command)
                || self.the_script_holds_the_job_token();
            self.credentials.github_command_line_is_logged_in |= logs_in;
            if logs_in {
                self.use_the_files_in_the_input_of(command);
                self.credentials.git = GitCredentials::JobTokenForTheOwnRepository;
            }
            return;
        }
        if !holds_the_job_token || arguments.is_empty() {
            return;
        }
        let group = words.first().copied().flatten();
        let subcommand = words.get(1).copied().flatten();
        let options: Vec<Option<&str>> = arguments
            .iter()
            .skip(2)
            .map(|word| word.static_text.as_deref())
            .collect();
        let reading_of_the_checks = reading_of_the_checks(
            group.unwrap_or_default(),
            subcommand.unwrap_or_default(),
            &options,
        );
        let known = group
            .filter(|_| self.targets_the_own_repository(command, arguments))
            .and_then(|group| permissions_of_github_command(group, subcommand));
        match known {
            Some(permissions) => {
                let of_the_checks = match reading_of_the_checks {
                    ReadingOfTheChecks::ReadsTheChecks => {
                        permissions_to_read_the_checks_of_a_pull_request()
                    }
                    ReadingOfTheChecks::DependsOnAnExpansion => {
                        self.needs.add_unknown(TokenUseWithoutAKnownNeed::Command(
                            name_of_a_github_command(group, subcommand),
                        ));
                        &[]
                    }
                    ReadingOfTheChecks::LeavesTheChecksOut => &[],
                };
                let of_options = arguments
                    .iter()
                    .skip(2)
                    .filter_map(|word| word.static_text.as_deref())
                    .flat_map(|option| {
                        permissions_of_a_github_command_option(
                            group.unwrap_or_default(),
                            subcommand.unwrap_or_default(),
                            option,
                        )
                    });
                for (scope, access) in permissions.iter().chain(of_the_checks).chain(of_options) {
                    self.needs.add(*scope, *access);
                }
            }
            None => {
                self.needs.add_unknown(TokenUseWithoutAKnownNeed::Command(
                    name_of_a_github_command(group, subcommand),
                ));
            }
        }
    }

    /// Whether the script mentions the job token in a place that this reading can not follow to a
    /// command, such as a function that prints it.
    fn the_script_holds_the_job_token(&self) -> bool {
        self.the_environment_holds_the_job_token()
            || !self.token_templates.is_empty()
            || !self.script_variables.is_empty()
    }

    /// The job token has access to the repository of the workflow only.
    fn targets_the_own_repository(
        &self,
        command: &ShellCommand,
        arguments: &[ShellCommandWord],
    ) -> bool {
        let mut words = arguments.iter();
        while let Some(word) = words.next() {
            let text = self.text_of(word.byte_range.clone());
            let repository = if matches!(text, "-R" | "--repo") {
                words
                    .next()
                    .map(|value| self.text_of(value.byte_range.clone()))
            } else {
                text.strip_prefix("--repo=")
                    .or_else(|| text.strip_prefix("-R"))
            };
            if let Some(repository) = repository {
                return names_the_own_repository(repository);
            }
        }
        command
            .assignments
            .iter()
            .find(|assignment| assignment.name == REPOSITORY_VARIABLE_OF_THE_GITHUB_COMMAND_LINE)
            .map_or_else(
                || {
                    self.holders
                        .github_command_line_works_on_the_own_repository()
                },
                |assignment| names_the_own_repository(self.text_of(assignment.byte_range.clone())),
            )
    }

    fn read_git_command(&mut self, arguments: &[ShellCommandWord], input_gives_the_token: bool) {
        self.use_the_files_named(FILES_WITH_GIT_CREDENTIALS);
        let mentions_the_job_token = self.a_word_gives_the_job_token(arguments);
        let subcommand = subcommand_of_git(arguments);
        if input_gives_the_token {
            self.credentials.git = GitCredentials::JobTokenForTheOwnRepository;
            self.needs.add(PermissionScope::Contents, AccessRank::Read);
        }
        let names_a_push = arguments
            .iter()
            .any(|word| word.static_text.as_deref() == Some("push"));
        match subcommand {
            Some("push") => self.read_git_push(arguments, mentions_the_job_token),
            Some("lfs" | "subtree") if names_a_push => {
                self.read_git_push(arguments, mentions_the_job_token);
            }
            Some("submodule")
                if arguments
                    .iter()
                    .any(|word| word.static_text.as_deref() == Some("foreach")) =>
            {
                let runs_a_push = CommandsThatCanRunGitPush {
                    function_names: &self.commands.function_names,
                }
                .shell_text_can_push(
                    &self
                        .texts_of(arguments)
                        .into_iter()
                        .skip_while(|word| *word != "foreach")
                        .skip(1)
                        .filter(|word| !word.starts_with('-'))
                        .collect::<Vec<_>>()
                        .join(" "),
                    ScriptShellFamily::Posix,
                );
                if runs_a_push {
                    self.credentials.note_a_possible_git_push(
                        self.needs,
                        TokenUseWithoutAKnownNeed::Command("git submodule foreach".to_owned()),
                    );
                }
            }
            None if arguments.iter().any(|word| word.static_text.is_none()) => {
                self.credentials.note_a_possible_git_push(
                    self.needs,
                    TokenUseWithoutAKnownNeed::Command("git".to_owned()),
                );
            }
            Some("remote" | "config") if mentions_the_job_token => {
                self.credentials.git = GitCredentials::JobTokenForTheOwnRepository;
                self.needs.add(PermissionScope::Contents, AccessRank::Read);
            }
            Some(_) if mentions_the_job_token => {
                self.needs.add(PermissionScope::Contents, AccessRank::Read);
            }
            Some(_) | None => {}
        }
    }

    fn read_git_push(&mut self, arguments: &[ShellCommandWord], mentions_the_job_token: bool) {
        let other_address = arguments.iter().any(|word| {
            let text = self.text_of(word.byte_range.clone());
            let is_an_address = text.contains("://") || text.contains("git@");
            is_an_address && !names_the_own_repository(text)
        });
        if mentions_the_job_token {
            self.needs.add(PermissionScope::Contents, AccessRank::Write);
        } else if !other_address {
            self.credentials.push_with_git(self.needs);
        }
    }

    /// `podman` and `nerdctl` take the commands and options of `docker`.
    ///
    /// - [What is Podman?][podman]
    /// - [nerdctl: Docker-compatible CLI for containerd][nerdctl]
    ///
    /// [podman]: https://docs.podman.io/en/latest/
    /// [nerdctl]: https://github.com/containerd/nerdctl#nerdctl-docker-compatible-cli-for-containerd
    fn read_docker_command(
        &mut self,
        program: &str,
        assigned: &[(&str, bool)],
        command: &'step ShellCommand,
        arguments: &'step [ShellCommandWord],
    ) {
        let subcommand = arguments
            .first()
            .and_then(|word| word.static_text.as_deref());
        let written = TokenUseWithoutAKnownNeed::Command(match subcommand {
            Some(subcommand) => format!("{program} {subcommand}"),
            None => program.to_owned(),
        });
        if self.hands_the_job_token_to_docker(subcommand, assigned, arguments) {
            self.needs.add_unknown(written);
        } else if self.shows_files_of_the_workspace_to_a_container(subcommand, arguments) {
            self.credentials
                .note_a_possible_git_push(self.needs, written);
        }
        let pushes = arguments.iter().any(|word| {
            let text = self.text_of(word.byte_range.clone());
            matches!(text, "push" | "--push") || text.contains("push=true")
        });
        match subcommand {
            Some("login") => {
                self.read_registry_login(&format!("{program} login"), command, arguments);
            }
            Some("push" | "buildx" | "build" | "compose" | "image") if pushes => {
                self.credentials.push_images(self.needs);
            }
            Some("pull") => self.credentials.explain_the_container_registry_login(),
            Some(_) | None => {}
        }
    }

    /// The job token opens `ghcr.io` and `docker.pkg.github.com` only.
    fn read_registry_login(
        &mut self,
        login: &str,
        command: &'step ShellCommand,
        arguments: &'step [ShellCommandWord],
    ) {
        let receives_the_job_token = self.input_gives_the_job_token(command)
            || self.a_word_gives_the_job_token(arguments)
            || self.names_a_file_with_the_job_token(arguments);
        let texts = self.texts_of(arguments);
        let names_the_github_registry = texts
            .iter()
            .any(|text| text.contains("ghcr.io") || text.contains("docker.pkg.github.com"));
        let mut follows_an_option = false;
        let names_another_registry = arguments.iter().any(|word| {
            let text = self.text_of_word(word);
            let is_an_operand = !std::mem::replace(&mut follows_an_option, text.starts_with('-'));
            is_an_operand
                && word.static_text.is_some()
                && !text.starts_with('-')
                && text.contains('.')
        }) && !names_the_github_registry;
        let can_name_the_github_registry = names_the_github_registry
            || !names_another_registry && arguments.iter().any(|word| word.static_text.is_none());
        let login = TokenUseWithoutAKnownNeed::Command(login.to_owned());
        if can_name_the_github_registry
            && (receives_the_job_token || self.the_script_holds_the_job_token())
        {
            self.use_the_files_in_the_input_of(command);
            self.credentials.log_in_to_the_container_registry(login);
            self.needs.add(PermissionScope::Packages, AccessRank::Read);
        } else if receives_the_job_token {
            self.needs.add_unknown(login);
        }
    }

    /// Whether the command logs in to a registry of container images with a program other than
    /// `docker`, or pushes or pulls after such a login.
    ///
    /// - [`oras login`][oras], [`helm registry login`][helm], [`skopeo login`][skopeo],
    ///   [`crane auth login`][crane], [`cosign login`][cosign], [`buildah login`][buildah],
    ///   [`regctl registry login`][regctl]
    ///
    /// [oras]: https://oras.land/docs/commands/oras_login
    /// [helm]: https://helm.sh/docs/helm/helm_registry_login/
    /// [skopeo]: https://github.com/containers/skopeo/blob/727df33817d036964833eb60a9b5ee37b3c6bdcd/docs/skopeo-login.1.md
    /// [crane]: https://github.com/google/go-containerregistry/blob/febfccb78789b2f707bc59eec66aae72c1d05708/cmd/crane/doc/crane_auth_login.md
    /// [cosign]: https://github.com/sigstore/cosign/blob/f3f035b91096657a55e06b250a0c60218b92c76d/doc/cosign_login.md
    /// [buildah]: https://github.com/containers/buildah/blob/abaf02af5a7c6a083716a1b04d4d725cf069c5c0/docs/buildah-login.1.md
    /// [regctl]: https://regclient.org/cli/regctl/registry/login/
    fn is_read_as_a_registry_client(
        &mut self,
        program: &str,
        command: &'step ShellCommand,
        arguments: &'step [ShellCommandWord],
    ) -> bool {
        let Some((_, words_of_a_push)) = REGISTRY_CLIENTS
            .iter()
            .find(|(client, _)| *client == program)
        else {
            return false;
        };
        let words: Vec<&str> = self
            .texts_of(arguments)
            .into_iter()
            .take_while(|word| !word.starts_with('-'))
            .take(3)
            .collect();
        if let Some(position) = words.iter().position(|word| *word == "login") {
            let login = [&[program], &words[..=position]].concat().join(" ");
            self.read_registry_login(&login, command, arguments);
            return true;
        }
        let holds_a_word_of = |known: &[&str]| words.iter().any(|word| known.contains(word));
        if self.credentials.container_registry_login == ContainerRegistryLogin::NotLoggedIn
            || self.a_word_gives_the_job_token(arguments)
        {
            false
        } else if holds_a_word_of(words_of_a_push) {
            self.credentials.push_images(self.needs);
            true
        } else if holds_a_word_of(WORDS_OF_COMMANDS_THAT_READ_A_REGISTRY) {
            self.credentials.explain_the_container_registry_login();
            true
        } else {
            false
        }
    }

    /// A container gets the variables that an option names, and a Compose file, a stack file and a
    /// bake file can read every variable.
    ///
    /// - `docker run --env NAME`: [Set environment variables][run]
    /// - [Interpolation in Compose files][compose]
    /// - [Variables in Bake][bake]
    ///
    /// [run]: https://docs.docker.com/reference/cli/docker/container/run/#env
    /// [compose]: https://docs.docker.com/compose/how-tos/environment-variables/variable-interpolation/
    /// [bake]: https://docs.docker.com/build/bake/variables/
    fn hands_the_job_token_to_docker(
        &self,
        subcommand: Option<&str>,
        assigned: &[(&str, bool)],
        arguments: &[ShellCommandWord],
    ) -> bool {
        if subcommand == Some("login") {
            return false;
        }
        if self.a_word_gives_the_job_token(arguments)
            || self.names_a_file_with_the_job_token(arguments)
        {
            return true;
        }
        let environment = self.environment_of_the_command(assigned);
        if environment.variables_with_the_job_token().next().is_none() {
            return false;
        }
        let reads_a_file_with_variables = match subcommand {
            Some("compose") => starts_or_builds_compose_services(arguments),
            Some("stack") => true,
            Some(_) | None => arguments
                .iter()
                .any(|word| word.static_text.as_deref() == Some("bake")),
        };
        let mut follows_an_option = false;
        let hands_over_through_an_option = arguments.iter().any(|word| {
            let text = self.text_of(word.byte_range.clone());
            let expands_to_options = word.static_text.is_none()
                && (text.contains("[@]") || text.starts_with('$') && !follows_an_option);
            follows_an_option = text.starts_with('-');
            expands_to_options
                || text.starts_with("--env-file")
                || environment.an_argument_names_a_variable_with_the_job_token(text)
        });
        reads_a_file_with_variables || hands_over_through_an_option
    }

    fn shows_files_of_the_workspace_to_a_container(
        &self,
        subcommand: Option<&str>,
        arguments: &[ShellCommandWord],
    ) -> bool {
        subcommand == Some("compose") && starts_or_builds_compose_services(arguments)
            || arguments.iter().any(|word| {
                let text = self.text_of(word.byte_range.clone());
                ["-v", "--volume", "--mount"]
                    .iter()
                    .any(|option| text.starts_with(option))
            })
    }

    fn read_node_package_command(
        &mut self,
        program: &str,
        assigned: &[(&str, bool)],
        command: &'step ShellCommand,
        arguments: &'step [ShellCommandWord],
    ) {
        let subcommand = arguments
            .first()
            .and_then(|word| word.static_text.as_deref());
        let publishes = subcommand == Some("publish");
        let asks_for_provenance = arguments
            .iter()
            .any(|word| word.static_text.as_deref() == Some("--provenance"));
        if publishes && asks_for_provenance {
            self.needs.add(PermissionScope::IdToken, AccessRank::Write);
        }
        let finds_the_token_in_a_file =
            self.use_the_files_named(CONFIGURATION_FILES_OF_NODE_PACKAGE_MANAGERS);
        let environment = self.environment_of_the_command(assigned);
        let mut variables: BTreeSet<&str> = environment.variables_with_the_job_token().collect();
        let uses_the_package_registry = variables
            .remove(TOKEN_VARIABLE_OF_THE_NODE_PACKAGE_REGISTRY)
            || finds_the_token_in_a_file;
        let other_token = !variables.is_empty()
            || self.a_word_gives_the_job_token(arguments)
            || self.names_a_file_with_the_job_token(arguments)
            || self.input_gives_the_job_token(command);
        if uses_the_package_registry && publishes {
            self.needs.add(PermissionScope::Packages, AccessRank::Write);
        }
        if other_token || uses_the_package_registry && !publishes {
            self.needs
                .add_unknown(TokenUseWithoutAKnownNeed::Command(name_with_operands(
                    program,
                    &self.texts_of(arguments),
                )));
        } else {
            self.note_when_it_can_push(command);
        }
    }
}

/// The name of a program without its directory, and the path of a file in the workspace as written.
fn program_of_a_command_name(name: &str) -> &str {
    if name.starts_with('/') {
        name.rsplit('/').next().unwrap_or(name)
    } else {
        name
    }
}

fn name_of_a_file(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn name_of_a_github_command(group: Option<&str>, subcommand: Option<&str>) -> String {
    [Some("gh"), group, subcommand]
        .into_iter()
        .map_while(|word| word)
        .take(if group == Some("api") { 2 } else { 3 })
        .collect::<Vec<_>>()
        .join(" ")
}

fn starts_or_builds_compose_services(arguments: &[ShellCommandWord]) -> bool {
    let holds = |subcommands: &[&str]| {
        arguments.iter().any(|word| {
            word.static_text
                .as_deref()
                .is_some_and(|text| subcommands.contains(&text))
        })
    };
    holds(&["build", "create", "exec", "run", "start", "up", "watch"])
        || !holds(&[
            "config", "cp", "down", "images", "kill", "logs", "ls", "ps", "pull", "push", "rm",
            "stop", "version",
        ])
}

/// Whether `push` follows `git` in a line that is no comment, as in `["git", "push"]`.
fn runs_git_push_in_some_line(script: &str) -> bool {
    script
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .flat_map(|line| line.split([';', '&', '|']))
        .any(|command| {
            let mut words = command
                .split(|character: char| {
                    !matches!(character, '-' | '_') && !character.is_ascii_alphanumeric()
                })
                .filter(|word| !word.is_empty() && *word != "exe");
            if !words.any(|word| word == "git") {
                return false;
            }
            match words.next() {
                Some("push") => true,
                Some(option) if option.starts_with('-') => words.any(|word| word == "push"),
                Some(_) | None => false,
            }
        })
}

/// The operand of a program such as `bash` that names a script file, as in `bash build.sh`.
fn script_file_operand<'words>(program: &str, arguments: &[&'words str]) -> Option<&'words str> {
    if !PROGRAMS_THAT_RUN_A_SCRIPT_FILE.contains(&program) {
        return None;
    }
    arguments
        .iter()
        .copied()
        .find(|text| !text.starts_with('-'))
        .filter(|operand| operand.contains(['/', '.']) && is_a_plain_word(operand))
}

/// `make release`, `npm run deploy`, `bash -c` or `node tools/release.mjs`.
fn name_with_operands(name: &str, arguments: &[&str]) -> String {
    let words: Vec<&str> = arguments
        .iter()
        .copied()
        .take_while(|word| is_a_plain_word(word))
        .collect();
    let named: &[&str] = match words.as_slice() {
        ["-m", _, ..] => &words[..2],
        ["exec" | "run", operand, ..] if !operand.starts_with('-') => &words[..2],
        ["-c", ..] => &words[..1],
        [first, ..] if !first.starts_with('-') => &words[..1],
        [..] => &[],
    };
    let named = match script_file_operand(name, arguments) {
        Some(file) if words.first() != Some(&"-m") => vec![file],
        Some(_) | None => named.to_vec(),
    };
    std::iter::once(name)
        .chain(named)
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_a_plain_word(text: &str) -> bool {
    !text.is_empty()
        && text.chars().all(|character| {
            character.is_ascii_alphanumeric()
                || matches!(character, '.' | '_' | '/' | '-' | ':' | '@')
        })
}

fn names_the_own_repository(text: &str) -> bool {
    ["GITHUB_REPOSITORY", "github.repository"]
        .iter()
        .any(|name| {
            text.match_indices(name)
                .any(|(start, _)| ends_as_a_name(&text[start + name.len()..]))
        })
}

fn ends_as_a_name(after_the_name: &str) -> bool {
    !after_the_name.starts_with(|next: char| next == '_' || next.is_ascii_alphanumeric())
}

fn expansions_of_the_variable(text: &str, name: &str) -> Vec<usize> {
    if name.is_empty() {
        return Vec::new();
    }
    text.match_indices(name)
        .map(|(start, _)| start)
        .filter(|start| {
            let opens = text[..*start].ends_with('$') || text[..*start].ends_with("${");
            opens && ends_as_a_name(&text[start + name.len()..])
        })
        .collect()
}

/// `git` takes `-c <name>=<value>` and `-C <directory>` before its subcommand.
fn subcommand_of_git(arguments: &[ShellCommandWord]) -> Option<&str> {
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        match word.static_text.as_deref() {
            Some("-c" | "-C") => {
                words.next();
            }
            Some(option) if option.starts_with('-') => {}
            Some(subcommand) => return Some(subcommand),
            None => return None,
        }
    }
    None
}
