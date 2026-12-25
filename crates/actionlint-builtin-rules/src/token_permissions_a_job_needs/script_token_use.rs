use std::collections::BTreeSet;
use std::ops::Range;

use actionlint_github_actions_expressions::syntax::{parse_expression, scan_template_expressions};
use actionlint_run_script_reading::{ShellCommand, ShellCommandWord, ShellCommands};
use actionlint_workflow_documents::model::PermissionScope;

use crate::permission_levels::AccessRank;
use crate::token_permissions_a_job_needs::github_command_line_permissions::{
    permissions_of_a_github_command_option, permissions_of_github_command,
};
use crate::token_permissions_a_job_needs::job_token_holders::JobTokenHolders;
use crate::token_permissions_a_job_needs::{
    CredentialsOfAJob, GitCredentials, TokenPermissionsAJobNeeds, TokenUseWithoutAKnownNeed,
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

/// Printing the token and storing it in a variable or a file sends it nowhere.
const PROGRAMS_THAT_ONLY_PASS_THE_TOKEN_ON: &[&str] = &[
    "[", "cat", "declare", "echo", "export", "local", "printf", "readonly", "sed", "tee", "test",
    "typeset",
];

const PROGRAMS_THAT_RUN_A_SCRIPT_FILE: &[&str] = &[
    "bash", "bun", "deno", "node", "perl", "pwsh", "python", "python3", "ruby", "sh", "zsh",
];

/// These subcommands build, check, test, install or publish a package, and run no `git push`.
const SUBCOMMANDS_WITHOUT_A_GIT_PUSH: &[(&str, &[&str])] = &[
    ("brew", &["install", "list", "update", "upgrade"]),
    ("bun", &["add", "ci", "i", "install", "test"]),
    (
        "cargo",
        &[
            "build", "check", "clippy", "doc", "fetch", "fmt", "install", "metadata", "publish",
            "test", "tree",
        ],
    ),
    (
        "go",
        &[
            "build", "env", "fmt", "install", "list", "mod", "test", "version", "vet",
        ],
    ),
    (
        "npm",
        &[
            "add", "audit", "ci", "config", "i", "install", "list", "ls", "outdated", "publish",
            "view",
        ],
    ),
    ("pip", &["install"]),
    ("pip3", &["install"]),
    ("pnpm", &["add", "i", "install", "publish"]),
    (
        "rustup",
        &[
            "component",
            "default",
            "show",
            "target",
            "toolchain",
            "update",
        ],
    ),
    ("yarn", &["add", "install", "publish"]),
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
        let pushes = runs_git_push_in_some_line(self.script);
        if pushes {
            self.credentials.push_with_git(self.needs);
        }
        let receives_the_job_token = self.the_environment_holds_the_job_token()
            || !self.token_templates.is_empty()
            || self.credentials.github_command_line_is_logged_in;
        let script = TokenUseWithoutAKnownNeed::ScriptInShell(shell);
        if receives_the_job_token {
            self.needs.add_unknown(script);
        } else if !pushes {
            self.credentials
                .note_a_possible_git_push(self.needs, script);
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
            let written = TokenUseWithoutAKnownNeed::Command(
                self.text_of(first_word.byte_range.clone()).replace('"', ""),
            );
            if self.the_environment_holds_the_job_token()
                || assigned.iter().any(|(_, holds)| *holds)
                || self.a_word_mentions_the_job_token(arguments)
            {
                self.needs.add_unknown(written);
            } else {
                self.credentials
                    .note_a_possible_git_push(self.needs, written);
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
        match program {
            "gh" => self.read_github_command(&assigned, arguments),
            "git" => self.read_git_command(arguments),
            "docker" => self.read_docker_command(&assigned, arguments),
            "npm" | "pnpm" | "yarn" | "bun" => {
                self.read_node_package_command(program, &assigned, arguments);
            }
            _ => {
                let runs_other_code =
                    self.runs_code_outside_the_script(program, arguments, function_names);
                let through_the_environment = runs_other_code
                    && (self.the_environment_holds_the_job_token()
                        || assigned.iter().any(|(_, holds)| *holds));
                let through_an_argument = !PROGRAMS_THAT_ONLY_PASS_THE_TOKEN_ON.contains(&program)
                    && self.a_word_mentions_the_job_token(arguments);
                if through_the_environment || through_an_argument {
                    let written = if runs_other_code {
                        name_with_operands(name, arguments)
                    } else {
                        name.clone()
                    };
                    self.needs
                        .add_unknown(TokenUseWithoutAKnownNeed::Command(written));
                } else if runs_other_code {
                    self.note_a_possible_git_push(name, arguments);
                }
            }
        }
    }

    fn runs_code_outside_the_script(
        &self,
        program: &str,
        arguments: &[ShellCommandWord],
        function_names: &BTreeSet<String>,
    ) -> bool {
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
                        && !function_names.contains(program)
                }),
            _ => !is_known_and_harmless(program),
        }
    }

    fn note_a_possible_git_push(&mut self, name: &str, arguments: &[ShellCommandWord]) {
        if runs_no_git_push(program_of_a_command_name(name), arguments) {
            return;
        }
        self.credentials.note_a_possible_git_push(
            self.needs,
            TokenUseWithoutAKnownNeed::Command(name_with_operands(name, arguments)),
        );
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
            if logs_in {
                self.credentials.git = GitCredentials::JobTokenForTheOwnRepository;
            }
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
                let of_options = arguments
                    .iter()
                    .skip(2)
                    .filter_map(|word| word.static_text.as_deref())
                    .flat_map(|option| {
                        permissions_of_a_github_command_option(
                            group.unwrap_or_default(),
                            command.unwrap_or_default(),
                            option,
                        )
                    });
                for (scope, access) in permissions.iter().chain(of_options) {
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
                self.note_a_possible_git_push("git submodule foreach", &[]);
            }
            None if arguments.iter().any(|word| word.static_text.is_none()) => {
                self.note_a_possible_git_push("git", &[]);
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

    fn read_docker_command(&mut self, assigned: &[(&str, bool)], arguments: &[ShellCommandWord]) {
        let subcommand = arguments
            .first()
            .and_then(|word| word.static_text.as_deref());
        let written = TokenUseWithoutAKnownNeed::Command(match subcommand {
            Some(subcommand) => format!("docker {subcommand}"),
            None => "docker".to_owned(),
        });
        if self.hands_the_job_token_to_docker(subcommand, assigned, arguments) {
            self.needs.add_unknown(written);
        } else if self.shows_files_of_the_workspace_to_a_container(subcommand, arguments) {
            self.credentials
                .note_a_possible_git_push(self.needs, written);
        }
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
            Some(_) | None => {}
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
        if self.a_word_mentions_the_job_token(arguments) {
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
        let environment = self.environment_of_the_command(assigned);
        let mut variables: BTreeSet<&str> = environment.variables_with_the_job_token().collect();
        let uses_the_package_registry =
            variables.remove(TOKEN_VARIABLE_OF_THE_NODE_PACKAGE_REGISTRY);
        let other_token = !variables.is_empty() || self.a_word_mentions_the_job_token(arguments);
        if uses_the_package_registry && publishes {
            self.needs.add(PermissionScope::Packages, AccessRank::Write);
        }
        if other_token || uses_the_package_registry && !publishes {
            self.needs
                .add_unknown(TokenUseWithoutAKnownNeed::Command(name_with_operands(
                    program, arguments,
                )));
        } else {
            self.note_a_possible_git_push(program, arguments);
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

fn runs_no_git_push(program: &str, arguments: &[ShellCommandWord]) -> bool {
    let words: Option<Vec<&str>> = arguments
        .iter()
        .map(|word| word.static_text.as_deref())
        .collect();
    if words.as_deref() == Some(&["--version"]) && !program.contains('/') {
        return true;
    }
    let subcommand = arguments
        .iter()
        .find(|word| {
            word.static_text
                .as_deref()
                .is_none_or(|text| !text.starts_with(['-', '+']))
        })
        .map(|word| word.static_text.as_deref());
    match subcommand {
        Some(Some(subcommand)) => SUBCOMMANDS_WITHOUT_A_GIT_PUSH
            .iter()
            .any(|(known, subcommands)| *known == program && subcommands.contains(&subcommand)),
        Some(None) => false,
        // `yarn` alone installs the packages.
        None => program == "yarn",
    }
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
        .filter(|operand| operand.contains(['/', '.']) && is_a_plain_word(operand))
}

/// `make release`, `npm run deploy`, `bash -c` or `node tools/release.mjs`.
fn name_with_operands(name: &str, arguments: &[ShellCommandWord]) -> String {
    let words: Vec<&str> = arguments
        .iter()
        .map_while(|word| word.static_text.as_deref())
        .take_while(|word| is_a_plain_word(word))
        .collect();
    let named: &[&str] = match words.as_slice() {
        ["-m", _, ..] | ["exec" | "run", _, ..] => &words[..2],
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
