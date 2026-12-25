use std::ops::Range;

use actionlint_run_script_reading::{ShellCommand, ShellCommandInput, ShellCommandWord};
use actionlint_workflow_documents::model::PermissionScope;

use crate::permission_levels::AccessRank;
use crate::token_permissions_a_job_needs::github_command_line_permissions::{
    permissions_of_a_github_command_option, permissions_of_github_command,
    permissions_to_read_the_checks_of_a_pull_request, reads_the_checks,
};
use crate::token_permissions_a_job_needs::job_token_holders::{
    HeldValue, JobTokenHolders, REPOSITORY_VARIABLE_OF_THE_GITHUB_COMMAND_LINE,
    TOKEN_VARIABLES_OF_THE_GITHUB_COMMAND_LINE, expressions_in,
};
use crate::token_permissions_a_job_needs::{
    CredentialsOfAJob, GitCredentials, TokenPermissionsAJobNeeds,
};

/// A step asks for an OpenID Connect token with the address and the token in these variables.
///
/// - [OpenID Connect reference][request-variables]
///
/// [request-variables]: https://docs.github.com/en/actions/reference/security/oidc#methods-for-requesting-the-oidc-token
const PREFIX_OF_THE_OPEN_ID_CONNECT_REQUEST_VARIABLES: &str = "ACTIONS_ID_TOKEN_REQUEST_";

/// Adds the permissions that the commands of a script need for certain.
pub(crate) fn add_permissions_of_a_script(
    script: &str,
    commands: &[ShellCommand],
    mut holders: JobTokenHolders,
    credentials: &mut CredentialsOfAJob,
    needs: &mut TokenPermissionsAJobNeeds,
) {
    let templates_with_the_job_token = expressions_in(script)
        .into_iter()
        .filter(|(_, expression)| holders.value_of_expression(expression) == HeldValue::JobToken)
        .map(|(template, _)| template)
        .collect();
    for name in commands.iter().flat_map(variables_that_a_command_sets) {
        holders.doubt_variable(name);
    }
    let mut reading = ScriptReading {
        script,
        holders,
        templates_with_the_job_token,
        credentials,
        needs,
    };
    for command in commands {
        reading.read_command(command);
    }
}

/// The variables that a command sets for the commands after it.
fn variables_that_a_command_sets(command: &ShellCommand) -> Vec<&str> {
    let mut words = command.words.iter().map(|word| word.static_text.as_deref());
    match words.next() {
        None | Some(Some("declare" | "export" | "local" | "readonly" | "typeset")) => command
            .assignments
            .iter()
            .map(|assignment| assignment.name.as_str())
            .collect(),
        Some(Some("read" | "unset")) => words.flatten().collect(),
        Some(_) => Vec::new(),
    }
}

struct ScriptReading<'step> {
    script: &'step str,
    holders: JobTokenHolders,
    templates_with_the_job_token: Vec<Range<usize>>,
    credentials: &'step mut CredentialsOfAJob,
    needs: &'step mut TokenPermissionsAJobNeeds,
}

impl<'step> ScriptReading<'step> {
    fn text(&self, range: &Range<usize>) -> &'step str {
        self.script.get(range.clone()).unwrap_or_default()
    }

    fn holds_the_job_token(&self, range: &Range<usize>) -> bool {
        let text = self.text(range);
        let is_no_default_of_another_variable = |before: &str| {
            let before = before.trim_end_matches('"');
            !["-", "=", "+"]
                .iter()
                .any(|operator| before.ends_with(&format!(":{operator}")))
        };
        self.templates_with_the_job_token.iter().any(|template| {
            range.start <= template.start
                && template.end <= range.end
                && is_no_default_of_another_variable(self.text(&(range.start..template.start)))
        }) || self.holders.variables_with_the_job_token().any(|name| {
            [format!("${name}"), format!("${{{name}}}")]
                .iter()
                .flat_map(|expansion| text.match_indices(expansion.as_str()))
                .any(|(start, expansion)| {
                    let after = &text[start + expansion.len()..];
                    let ends_the_name = expansion.ends_with('}')
                        || !after
                            .starts_with(|next: char| next == '_' || next.is_ascii_alphanumeric());
                    ends_the_name && is_no_default_of_another_variable(&text[..start])
                })
        })
    }

    fn read_command(&mut self, command: &ShellCommand) {
        let Some((first_word, arguments)) = command.words.split_first() else {
            return;
        };
        match first_word.static_text.as_deref() {
            Some("gh") => self.read_github_command(command, arguments),
            Some("git") => self.read_git_command(arguments),
            Some("buildah" | "docker" | "helm" | "nerdctl" | "oras" | "podman") => {
                self.read_registry_command(command, arguments);
            }
            Some("curl")
                if self
                    .text(&command.byte_range)
                    .contains(PREFIX_OF_THE_OPEN_ID_CONNECT_REQUEST_VARIABLES) =>
            {
                self.needs.add(PermissionScope::IdToken, AccessRank::Write);
            }
            Some(_) | None => {}
        }
    }

    fn github_command_line_uses_the_job_token(&self, command: &ShellCommand) -> bool {
        TOKEN_VARIABLES_OF_THE_GITHUB_COMMAND_LINE
            .into_iter()
            .find_map(|variable| {
                command
                    .assignments
                    .iter()
                    .find(|assignment| assignment.name == variable)
                    .map(|assignment| self.holds_the_job_token(&assignment.byte_range))
                    .or_else(|| {
                        let held = self.holders.variable(variable)?;
                        Some(held == HeldValue::JobToken)
                    })
            })
            .unwrap_or(false)
    }

    fn read_github_command(&mut self, command: &ShellCommand, arguments: &[ShellCommandWord]) {
        let words: Vec<Option<&str>> = arguments
            .iter()
            .map(|word| word.static_text.as_deref())
            .collect();
        let [Some(group), Some(subcommand), options @ ..] = words.as_slice() else {
            return;
        };
        if matches!(
            (*group, *subcommand),
            ("auth", "setup-git") | ("repo", "clone")
        ) {
            self.credentials.doubt_the_remote_repository();
        }
        if options.contains(&Some("--help"))
            || !self.github_command_line_uses_the_job_token(command)
            || !self.github_command_works_on_the_own_repository(command, arguments)
        {
            return;
        }
        let of_the_checks = if reads_the_checks(group, subcommand, options) {
            permissions_to_read_the_checks_of_a_pull_request()
        } else {
            &[]
        };
        let of_the_options = options
            .iter()
            .flatten()
            .flat_map(|option| permissions_of_a_github_command_option(group, subcommand, option));
        for (scope, access) in permissions_of_github_command(group, subcommand)
            .iter()
            .chain(of_the_checks)
            .chain(of_the_options)
        {
            self.needs.add(*scope, *access);
        }
    }

    /// The job token has access to the repository of the workflow only.
    fn github_command_works_on_the_own_repository(
        &self,
        command: &ShellCommand,
        arguments: &[ShellCommandWord],
    ) -> bool {
        let texts: Vec<&str> = arguments
            .iter()
            .map(|word| self.text(&word.byte_range))
            .collect();
        let named_repository = texts
            .iter()
            .enumerate()
            .find_map(|(index, text)| match *text {
                "-R" | "--repo" => Some(texts.get(index + 1).copied().unwrap_or_default()),
                _ => text
                    .strip_prefix("--repo=")
                    .or_else(|| text.strip_prefix("-R"))
                    .or_else(|| text.contains("://").then_some(*text)),
            })
            .or_else(|| {
                command
                    .assignments
                    .iter()
                    .find(|assignment| {
                        assignment.name == REPOSITORY_VARIABLE_OF_THE_GITHUB_COMMAND_LINE
                    })
                    .map(|assignment| self.text(&assignment.byte_range))
            });
        match named_repository {
            Some(repository) => names_the_own_repository(repository),
            None => self
                .holders
                .variable(REPOSITORY_VARIABLE_OF_THE_GITHUB_COMMAND_LINE)
                .map_or(
                    !self.credentials.another_repository_can_be_in_the_workspace,
                    |held| held == HeldValue::OwnRepository,
                ),
        }
    }

    fn read_git_command(&mut self, arguments: &[ShellCommandWord]) {
        let Some((subcommand, operands)) = subcommand_of_git(arguments) else {
            return;
        };
        let has_the_operand = |searched: &str| {
            operands
                .iter()
                .any(|word| word.static_text.as_deref() == Some(searched))
        };
        let configures_a_connection = arguments.iter().any(|word| {
            let text = self.text(&word.byte_range).trim_start_matches(['"', '\'']);
            ["credential", "http.", "remote.", "url."]
                .iter()
                .any(|section| text.starts_with(section))
        });
        let has_an_address_with_the_job_token = operands.iter().any(|word| {
            names_the_own_repository(self.text(&word.byte_range))
                && self.holds_the_job_token(&word.byte_range)
        });
        match subcommand {
            "push" if !configures_a_connection => self.read_git_push(operands),
            "clone" | "remote" if has_an_address_with_the_job_token => {
                if subcommand == "clone" {
                    self.needs.add(PermissionScope::Contents, AccessRank::Read);
                }
                self.credentials.use_the_job_token_for_git();
            }
            "remote" if !has_the_operand("add") && !has_the_operand("set-url") => {}
            "config" if !configures_a_connection => {}
            "clone" | "config" | "credential" | "init" | "remote" => {
                self.credentials.doubt_the_remote_repository();
            }
            _ => {}
        }
    }

    fn read_git_push(&mut self, operands: &[ShellCommandWord]) {
        let remote = operands
            .iter()
            .find(|word| !self.text(&word.byte_range).starts_with('-'));
        let address = remote
            .map(|remote| self.text(&remote.byte_range))
            .filter(|text| text.contains("://"));
        let has_the_job_token_in_the_address =
            remote.is_some_and(|remote| self.holds_the_job_token(&remote.byte_range));
        let goes_to_the_own_repository = match address {
            Some(address) => names_the_own_repository(address),
            None => remote.is_none_or(|remote| {
                remote
                    .static_text
                    .as_deref()
                    .is_some_and(|name| !name.contains('@'))
            }),
        };
        let has_the_kept_credentials =
            self.credentials.git == Some(GitCredentials::JobTokenForTheOwnRepository);
        if goes_to_the_own_repository
            && (has_the_kept_credentials || has_the_job_token_in_the_address)
        {
            self.needs.add(PermissionScope::Contents, AccessRank::Write);
        }
    }

    /// The job token opens the container registry of GitHub, `ghcr.io`.
    ///
    /// - [Working with the Container registry][container-registry]
    ///
    /// [container-registry]: https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry#authenticating-in-a-github-actions-workflow
    fn read_registry_command(&mut self, command: &ShellCommand, arguments: &[ShellCommandWord]) {
        let subcommands: Vec<&str> = arguments
            .iter()
            .map_while(|word| word.static_text.as_deref())
            .take_while(|word| !word.starts_with('-'))
            .take(2)
            .collect();
        let has_an_option = |searched: &str| {
            arguments
                .iter()
                .any(|word| self.text(&word.byte_range) == searched)
        };
        let names_the_github_registry = arguments
            .iter()
            .any(|word| self.text(&word.byte_range).contains("ghcr.io"));
        if subcommands.contains(&"login") {
            let password_is_the_job_token = self.input_is_the_job_token(command)
                || arguments
                    .iter()
                    .any(|word| self.holds_the_job_token(&word.byte_range));
            if names_the_github_registry && password_is_the_job_token {
                self.credentials
                    .container_registries
                    .opened_by_the_job_token = true;
            } else {
                self.credentials.container_registries.others_are_open = true;
            }
            return;
        }
        let access = if subcommands.contains(&"push")
            || subcommands.contains(&"build") && has_an_option("--push")
        {
            AccessRank::Write
        } else if subcommands.contains(&"pull") {
            AccessRank::Read
        } else {
            return;
        };
        let has_an_image_from_an_expansion = arguments.iter().any(|word| {
            word.static_text.is_none() && !self.text(&word.byte_range).starts_with('-')
        });
        if self
            .credentials
            .container_registries
            .job_token_opens_the_image(names_the_github_registry, has_an_image_from_an_expansion)
        {
            self.needs.add(PermissionScope::Packages, access);
        }
    }

    fn input_is_the_job_token(&self, command: &ShellCommand) -> bool {
        match &command.standard_input {
            None => false,
            Some(ShellCommandInput::HereString { byte_range }) => {
                self.holds_the_job_token(byte_range)
            }
            Some(ShellCommandInput::Pipe {
                byte_range_of_the_printing_command,
            }) => {
                let printing = self.text(byte_range_of_the_printing_command);
                (printing.starts_with("echo ") || printing.starts_with("printf "))
                    && self.holds_the_job_token(byte_range_of_the_printing_command)
            }
        }
    }
}

/// Whether the text names the repository of the workflow or its wiki, with `$GITHUB_REPOSITORY` or
/// with `github.repository`.
fn names_the_own_repository(text: &str) -> bool {
    ["GITHUB_REPOSITORY", "github.repository"]
        .iter()
        .flat_map(|name| text.split(name).skip(1))
        .any(|after_the_name| {
            let mut rest = after_the_name.trim_start_matches([' ', '}']);
            for suffix in [".wiki", ".git"] {
                rest = rest.strip_prefix(suffix).unwrap_or(rest);
            }
            rest.is_empty() || rest.starts_with(['"', '\'', '/'])
        })
}

/// `git` takes `-c <name>=<value>` and `-C <directory>` before its subcommand.
fn subcommand_of_git(arguments: &[ShellCommandWord]) -> Option<(&str, &[ShellCommandWord])> {
    let mut remaining = arguments;
    while let Some((word, after_the_word)) = remaining.split_first() {
        remaining = after_the_word;
        match word.static_text.as_deref()? {
            "-c" | "-C" => remaining = remaining.split_first()?.1,
            option if option.starts_with('-') => {}
            subcommand => return Some((subcommand, remaining)),
        }
    }
    None
}
