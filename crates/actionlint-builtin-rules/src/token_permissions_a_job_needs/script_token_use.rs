use std::collections::BTreeSet;
use std::ops::Range;

use actionlint_github_actions_expressions::syntax::{parse_expression, scan_template_expressions};
use actionlint_run_script_reading::{ShellCommand, ShellCommandWord, ShellCommands};
use actionlint_workflow_documents::model::PermissionScope;

use crate::permission_levels::AccessRank;
use crate::token_permissions_a_job_needs::github_command_line_permissions::permissions_of_github_command;
use crate::token_permissions_a_job_needs::job_token_holders::JobTokenHolders;
use crate::token_permissions_a_job_needs::{
    CredentialsOfAJob, TokenPermissionsAJobNeeds, TokenUseWithoutAKnownNeed,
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

/// These programs send no variable of their environment to GitHub.
const PROGRAMS_THAT_SEND_NO_VARIABLE_OF_THEIR_ENVIRONMENT: &[&str] = &[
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
    "command",
    "continue",
    "cp",
    "curl",
    "cut",
    "date",
    "declare",
    "df",
    "diff",
    "dirname",
    "docker",
    "dpkg",
    "dpkg-deb",
    "du",
    "echo",
    "exit",
    "export",
    "false",
    "file",
    "git",
    "grep",
    "gunzip",
    "gzip",
    "head",
    "jq",
    "let",
    "ln",
    "local",
    "ls",
    "mkdir",
    "mktemp",
    "mv",
    "popd",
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
    "trap",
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

/// Printing the token and storing it in a variable or a file sends it nowhere.
const PROGRAMS_THAT_ONLY_PASS_THE_TOKEN_ON: &[&str] = &[
    "[", "cat", "declare", "echo", "export", "local", "printf", "readonly", "sed", "tee", "test",
    "typeset",
];

const PROGRAMS_THAT_RUN_A_SCRIPT_FILE: &[&str] = &[
    "bash", "bun", "deno", "node", "perl", "pwsh", "python", "python3", "ruby", "sh", "zsh",
];

/// The commands of a script when a reader understands its shell, or else the name of the shell.
pub(crate) enum CommandsOfAScript {
    Read(ShellCommands),
    Unread { shell: String },
}

pub(crate) struct ScriptTokenUse<'step> {
    script: &'step str,
    holders: JobTokenHolders,
    /// The variables of the script that hold the job token, without `export`.
    script_variables: BTreeSet<String>,
    token_templates: Vec<Range<usize>>,
    credentials: &'step mut CredentialsOfAJob,
    needs: &'step mut TokenPermissionsAJobNeeds,
}

impl<'step> ScriptTokenUse<'step> {
    pub(crate) fn new(
        script: &'step str,
        holders: JobTokenHolders,
        credentials: &'step mut CredentialsOfAJob,
        needs: &'step mut TokenPermissionsAJobNeeds,
    ) -> Self {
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
        Self {
            script,
            holders,
            script_variables: BTreeSet::new(),
            token_templates,
            credentials,
            needs,
        }
    }

    pub(crate) fn read(mut self, commands: CommandsOfAScript) {
        if self
            .script
            .contains(PREFIX_OF_THE_OPEN_ID_CONNECT_REQUEST_VARIABLES)
        {
            self.needs.add(PermissionScope::IdToken, AccessRank::Write);
        }
        match commands {
            CommandsOfAScript::Read(commands) => {
                for command in &commands.commands {
                    self.read_command(command, &commands.function_names);
                }
            }
            CommandsOfAScript::Unread { shell } => self.read_script_without_a_reader(shell),
        }
        let writes_the_token_to_the_environment_of_later_steps =
            self.script.contains("GITHUB_ENV") && self.mentions_the_job_token(0..self.script.len());
        if writes_the_token_to_the_environment_of_later_steps {
            self.credentials.runner_environment_file_holds_the_job_token = true;
        }
    }

    fn read_script_without_a_reader(&mut self, shell: String) {
        let pushes = self
            .script
            .lines()
            .any(|line| line.trim_start().starts_with("git push"));
        if pushes && self.credentials.git_credentials_hold_the_job_token {
            self.needs.add(PermissionScope::Contents, AccessRank::Write);
        }
        let receives_the_job_token = self.the_environment_holds_the_job_token()
            || !self.token_templates.is_empty()
            || self.credentials.github_command_line_is_logged_in;
        if receives_the_job_token {
            self.needs
                .add_unknown(TokenUseWithoutAKnownNeed::ScriptInShell(shell));
        }
    }

    fn the_environment_holds_the_job_token(&self) -> bool {
        self.holders.variables_with_the_job_token().next().is_some()
    }

    fn text_of(&self, range: Range<usize>) -> &'step str {
        self.script.get(range).unwrap_or_default()
    }

    fn mentions_the_job_token(&self, range: Range<usize>) -> bool {
        let template = self
            .token_templates
            .iter()
            .any(|template| template.start < range.end && range.start < template.end);
        let text = self.text_of(range);
        template
            || self
                .holders
                .variables_with_the_job_token()
                .chain(self.script_variables.iter().map(String::as_str))
                .any(|name| expands_the_variable(text, name))
    }

    fn a_word_mentions_the_job_token(&self, words: &[ShellCommandWord]) -> bool {
        words
            .iter()
            .any(|word| self.mentions_the_job_token(word.byte_range.clone()))
    }

    fn read_command(&mut self, command: &ShellCommand, function_names: &BTreeSet<String>) {
        let assigned: Vec<(&str, bool)> = command
            .assignments
            .iter()
            .map(|assignment| {
                (
                    assignment.name.as_str(),
                    self.mentions_the_job_token(assignment.byte_range.clone()),
                )
            })
            .collect();
        let Some((first_word, arguments)) = command.words.split_first() else {
            for (variable, holds_the_job_token) in assigned {
                self.assign(variable, holds_the_job_token);
            }
            return;
        };
        let Some(name) = &first_word.static_text else {
            if self.the_environment_holds_the_job_token()
                || assigned.iter().any(|(_, holds)| *holds)
                || self.a_word_mentions_the_job_token(arguments)
            {
                let written = self.text_of(first_word.byte_range.clone());
                self.needs
                    .add_unknown(TokenUseWithoutAKnownNeed::Command(written.to_owned()));
            }
            return;
        };
        let program = name.rsplit('/').next().unwrap_or(name);
        match program {
            "export" | "declare" | "typeset" => {
                for (variable, holds_the_job_token) in assigned {
                    self.assign(variable, holds_the_job_token);
                    self.holders.set_variable(variable, holds_the_job_token);
                }
                return;
            }
            "local" | "readonly" => {
                for (variable, holds_the_job_token) in assigned {
                    self.assign(variable, holds_the_job_token);
                }
                return;
            }
            _ if function_names.contains(name) => return,
            _ => {}
        }
        if self.credentials.git_credentials_hold_the_job_token
            && runs_a_file_of_the_repository(name, arguments)
        {
            self.needs.runs_a_repository_script_with_git_credentials = true;
        }
        match program {
            "gh" => self.read_github_command(&assigned, arguments),
            "git" => self.read_git_command(arguments),
            "docker" => self.read_docker_command(arguments),
            "npm" | "pnpm" | "yarn" | "bun" => {
                self.read_node_package_command(program, &assigned, arguments);
            }
            _ => {
                let through_the_environment = !PROGRAMS_THAT_SEND_NO_VARIABLE_OF_THEIR_ENVIRONMENT
                    .contains(&program)
                    && (self.the_environment_holds_the_job_token()
                        || assigned.iter().any(|(_, holds)| *holds));
                let through_an_argument = !PROGRAMS_THAT_ONLY_PASS_THE_TOKEN_ON.contains(&program)
                    && self.a_word_mentions_the_job_token(arguments);
                if through_the_environment || through_an_argument {
                    self.needs.add_unknown(TokenUseWithoutAKnownNeed::Command(
                        name_with_its_script_file(name, arguments),
                    ));
                }
            }
        }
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

    fn read_github_command(&mut self, assigned: &[(&str, bool)], arguments: &[ShellCommandWord]) {
        let holds_the_job_token = self.github_command_line_holds_the_job_token(assigned);
        let words: Vec<Option<&str>> = arguments
            .iter()
            .take(2)
            .map(|word| word.static_text.as_deref())
            .collect();
        if let [Some("auth"), Some("login" | "setup-git")] = words.as_slice() {
            let token_from_the_standard_input = self.the_environment_holds_the_job_token()
                || !self.token_templates.is_empty()
                || !self.script_variables.is_empty();
            let logs_in = holds_the_job_token || token_from_the_standard_input;
            self.credentials.github_command_line_is_logged_in |= logs_in;
            self.credentials.git_credentials_hold_the_job_token |= logs_in;
            return;
        }
        if !holds_the_job_token || arguments.is_empty() {
            return;
        }
        let group = words.first().copied().flatten();
        let command = words.get(1).copied().flatten();
        let known = group
            .filter(|_| self.targets_the_own_repository(arguments))
            .and_then(|group| permissions_of_github_command(group, command));
        match known {
            Some(permissions) => {
                for (scope, access) in permissions {
                    self.needs.add(*scope, *access);
                }
            }
            None => {
                let written: Vec<&str> = [Some("gh"), group, command]
                    .into_iter()
                    .map_while(|word| word)
                    .take(if group == Some("api") { 2 } else { 3 })
                    .collect();
                self.needs
                    .add_unknown(TokenUseWithoutAKnownNeed::Command(written.join(" ")));
            }
        }
    }

    /// The job token has access to the repository of the workflow only.
    fn targets_the_own_repository(&self, arguments: &[ShellCommandWord]) -> bool {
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
        true
    }

    fn read_git_command(&mut self, arguments: &[ShellCommandWord]) {
        let mentions_the_job_token = self.a_word_mentions_the_job_token(arguments);
        let subcommand = subcommand_of_git(arguments);
        match subcommand {
            Some("push") => {
                let other_address = arguments.iter().any(|word| {
                    let text = self.text_of(word.byte_range.clone());
                    let is_an_address = text.contains("://") || text.contains("git@");
                    is_an_address && !names_the_own_repository(text)
                });
                let pushes_with_the_job_token = mentions_the_job_token
                    || self.credentials.git_credentials_hold_the_job_token && !other_address;
                if pushes_with_the_job_token {
                    self.needs.add(PermissionScope::Contents, AccessRank::Write);
                }
            }
            Some("remote" | "config") if mentions_the_job_token => {
                self.credentials.git_credentials_hold_the_job_token = true;
                self.needs.add(PermissionScope::Contents, AccessRank::Read);
            }
            Some(_) if mentions_the_job_token => {
                self.needs.add(PermissionScope::Contents, AccessRank::Read);
            }
            Some(_) | None => {}
        }
    }

    fn read_docker_command(&mut self, arguments: &[ShellCommandWord]) {
        let subcommand = arguments
            .first()
            .and_then(|word| word.static_text.as_deref());
        let names_the_github_registry = arguments
            .iter()
            .any(|word| self.text_of(word.byte_range.clone()).contains("ghcr.io"));
        let pushes = arguments.iter().any(|word| {
            let text = self.text_of(word.byte_range.clone());
            matches!(text, "push" | "--push") || text.contains("push=true")
        });
        match subcommand {
            Some("login") => {
                let token_from_the_standard_input = self.the_environment_holds_the_job_token()
                    || !self.token_templates.is_empty()
                    || !self.script_variables.is_empty();
                if token_from_the_standard_input
                    && (names_the_github_registry
                        || arguments.iter().any(|word| word.static_text.is_none()))
                {
                    self.credentials.log_in_to_the_container_registry(
                        TokenUseWithoutAKnownNeed::Command("docker login".to_owned()),
                    );
                    self.needs.add(PermissionScope::Packages, AccessRank::Read);
                }
            }
            Some("push" | "buildx" | "build" | "compose" | "image") if pushes => {
                self.credentials.push_images(self.needs);
            }
            Some("pull") => self.credentials.explain_the_container_registry_login(),
            Some(_) | None => {
                if self.a_word_mentions_the_job_token(arguments) {
                    self.needs
                        .add_unknown(TokenUseWithoutAKnownNeed::Command("docker".to_owned()));
                }
            }
        }
    }

    fn read_node_package_command(
        &mut self,
        program: &str,
        assigned: &[(&str, bool)],
        arguments: &[ShellCommandWord],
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
        let mut variables: BTreeSet<&str> = self.holders.variables_with_the_job_token().collect();
        for (variable, holds_the_job_token) in assigned {
            if *holds_the_job_token {
                variables.insert(variable);
            } else {
                variables.remove(variable);
            }
        }
        let uses_the_package_registry =
            variables.remove(TOKEN_VARIABLE_OF_THE_NODE_PACKAGE_REGISTRY);
        let other_token = !variables.is_empty() || self.a_word_mentions_the_job_token(arguments);
        let package_access = match subcommand {
            Some("publish") => Some(AccessRank::Write),
            Some("add" | "ci" | "i" | "install") => Some(AccessRank::Read),
            Some(_) | None => None,
        };
        match package_access {
            Some(access) if uses_the_package_registry => {
                self.needs.add(PermissionScope::Packages, access);
            }
            None if uses_the_package_registry => {
                self.needs
                    .add_unknown(TokenUseWithoutAKnownNeed::Command(program.to_owned()));
            }
            Some(_) | None => {}
        }
        if other_token {
            self.needs
                .add_unknown(TokenUseWithoutAKnownNeed::Command(program.to_owned()));
        }
    }
}

/// The operand of a program such as `bash` that names a script file, as in `bash build.sh`.
fn script_file_operand<'words>(
    program: &str,
    arguments: &'words [ShellCommandWord],
) -> Option<&'words str> {
    if !PROGRAMS_THAT_RUN_A_SCRIPT_FILE.contains(&program) {
        return None;
    }
    arguments
        .iter()
        .filter_map(|word| word.static_text.as_deref())
        .find(|text| !text.starts_with('-'))
        .filter(|operand| operand.contains(['/', '.']))
}

fn name_with_its_script_file(program: &str, arguments: &[ShellCommandWord]) -> String {
    match script_file_operand(program, arguments) {
        Some(file) => format!("{program} {file}"),
        None => program.to_owned(),
    }
}

/// `./build.sh` and `bash scripts/build.sh` run a file of the checkout.
fn runs_a_file_of_the_repository(program: &str, arguments: &[ShellCommandWord]) -> bool {
    let is_a_relative_path = |text: &str| text.contains('/') && !text.starts_with('/');
    is_a_relative_path(program)
        || script_file_operand(program, arguments).is_some_and(|file| !file.starts_with('/'))
}

fn names_the_own_repository(text: &str) -> bool {
    text.contains("GITHUB_REPOSITORY") || text.contains("github.repository")
}

fn expands_the_variable(text: &str, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    text.match_indices(name).any(|(start, _)| {
        let opens = text[..start].ends_with('$') || text[..start].ends_with("${");
        let ends = !text[start + name.len()..]
            .starts_with(|next: char| next == '_' || next.is_ascii_alphanumeric());
        opens && ends
    })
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
