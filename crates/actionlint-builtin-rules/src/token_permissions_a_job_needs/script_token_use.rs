use std::ops::Range;

use actionlint_run_script_reading::ShellCommand;
use actionlint_run_script_reading::ShellCommandInput;
use actionlint_run_script_reading::ShellCommandWord;
use actionlint_workflow_documents::model::PermissionScope;

use crate::permission_levels::AccessRank;
use crate::token_permissions_a_job_needs::CredentialsOfAJob;
use crate::token_permissions_a_job_needs::GitCredentials;
use crate::token_permissions_a_job_needs::TokenPermissionsAJobNeeds;
use crate::token_permissions_a_job_needs::github_command_line_permissions::permissions_of_github_command;
use crate::token_permissions_a_job_needs::job_token_holders::HeldValue;
use crate::token_permissions_a_job_needs::job_token_holders::JobTokenHolders;
use crate::token_permissions_a_job_needs::job_token_holders::REPOSITORY_VARIABLE_OF_THE_GITHUB_COMMAND_LINE;
use crate::token_permissions_a_job_needs::job_token_holders::TOKEN_VARIABLES_OF_THE_GITHUB_COMMAND_LINE;
use crate::token_permissions_a_job_needs::job_token_holders::expressions_in;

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
    starts_in_the_workspace: bool,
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
        is_in_the_workspace: starts_in_the_workspace,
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
    /// Another directory can hold another repository.
    is_in_the_workspace: bool,
    credentials: &'step mut CredentialsOfAJob,
    needs: &'step mut TokenPermissionsAJobNeeds,
}

impl<'step> ScriptReading<'step> {
    fn text(&self, range: &Range<usize>) -> &'step str {
        self.script.get(range.clone()).unwrap_or_default()
    }

    fn holds_the_job_token(&self, range: &Range<usize>) -> bool {
        let text = self.text(range);
        let has_a_default_of_a_variable = [":-", ":=", ":+"]
            .iter()
            .any(|operator| text.contains(operator));
        if has_a_default_of_a_variable {
            return false;
        }
        self.templates_with_the_job_token
            .iter()
            .any(|template| range.start <= template.start && template.end <= range.end)
            || self.holders.variables_with_the_job_token().any(|name| {
                [format!("${name}"), format!("${{{name}}}")]
                    .iter()
                    .flat_map(|expansion| text.match_indices(expansion.as_str()))
                    .any(|(start, expansion)| {
                        let after = &text[start + expansion.len()..];
                        expansion.ends_with('}')
                            || !after.starts_with(|next: char| {
                                next == '_' || next.is_ascii_alphanumeric()
                            })
                    })
            })
    }

    fn read_command(&mut self, command: &ShellCommand) {
        let Some((first_word, arguments)) = command.words.split_first() else {
            return;
        };
        let only_prints_its_help = arguments
            .iter()
            .any(|word| matches!(word.static_text.as_deref(), Some("--help" | "-h")));
        if only_prints_its_help {
            return;
        }
        match first_word.static_text.as_deref() {
            Some("gh") => self.read_github_command(command, arguments),
            Some("git") => self.read_git_command(command, arguments),
            Some("cd" | "popd" | "pushd") => self.is_in_the_workspace = false,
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
        let [group, subcommand, options @ ..] = arguments else {
            return;
        };
        let (Some(group), Some(subcommand)) = (&group.static_text, &subcommand.static_text) else {
            return;
        };
        match (group.as_str(), subcommand.as_str()) {
            ("repo", "fork") => self.doubt_the_remotes(),
            ("repo", "set-default") => {
                self.credentials
                    .github_command_line_can_work_on_another_repository = true;
            }
            _ => {}
        }
        let filters_by_workflow = group == "run" && matches!(subcommand.as_str(), "list" | "ls");
        let makes_another_request = options.iter().any(|option| {
            let option = self.text(&option.byte_range);
            matches!(option, "--dry-run" | "--web")
                || option == "-w" && !filters_by_workflow
                || group == "attestation"
                    && ["--bundle", "--owner", "-b", "-o"]
                        .iter()
                        .any(|other_source| option.starts_with(other_source))
        });
        if !makes_another_request
            && !command.a_wrapper_can_change_the_environment
            && self.github_command_line_uses_the_job_token(command)
            && self.github_command_works_on_the_own_repository(command, options)
        {
            for (scope, access) in permissions_of_github_command(group, subcommand) {
                self.needs.add(*scope, *access);
            }
        }
    }

    /// The job token has access to the repository of the workflow only.
    fn github_command_works_on_the_own_repository(
        &self,
        command: &ShellCommand,
        options: &[ShellCommandWord],
    ) -> bool {
        let texts: Vec<&str> = options
            .iter()
            .map(|word| self.text(&word.byte_range))
            .collect();
        let mut named_repositories: Vec<&str> = texts
            .iter()
            .enumerate()
            .filter_map(|(index, text)| match *text {
                "-R" | "--repo" => Some(texts.get(index + 1).copied().unwrap_or_default()),
                _ => text
                    .strip_prefix("--repo=")
                    .or_else(|| text.strip_prefix("-R"))
                    .or_else(|| {
                        let is_an_address = text.trim_matches(['"', '\'']).starts_with("https://");
                        is_an_address.then_some(*text)
                    }),
            })
            .collect();
        if named_repositories.is_empty() {
            named_repositories.extend(command.assignments.iter().find_map(|assignment| {
                self.text(&assignment.byte_range)
                    .strip_prefix(REPOSITORY_VARIABLE_OF_THE_GITHUB_COMMAND_LINE)?
                    .strip_prefix('=')
            }));
        }
        if !named_repositories.is_empty() {
            return named_repositories.iter().all(|repository| {
                text_before_the_own_repository(repository)
                    .is_some_and(|before| before.is_empty() || is_the_address_of_github(&before))
            });
        }
        match self
            .holders
            .variable(REPOSITORY_VARIABLE_OF_THE_GITHUB_COMMAND_LINE)
        {
            Some(held) => held == HeldValue::OwnRepository,
            None => {
                self.is_in_the_workspace
                    && !self
                        .credentials
                        .github_command_line_can_work_on_another_repository
            }
        }
    }

    fn read_git_command(&mut self, command: &ShellCommand, arguments: &[ShellCommandWord]) {
        let Some((global_options, subcommand, options_and_operands)) = subcommand_of_git(arguments)
        else {
            return;
        };
        let operands: Vec<&ShellCommandWord> = options_and_operands
            .iter()
            .filter(|word| !self.text(&word.byte_range).starts_with('-'))
            .collect();
        let configures_a_connection = arguments.iter().any(|word| {
            let text = self.text(&word.byte_range).trim_start_matches(['"', '\'']);
            ["branch.", "credential", "http.", "remote.", "url."]
                .iter()
                .any(|section| text.starts_with(section))
        });
        let is_in_the_checkout = self.is_in_the_workspace
            && !command.a_wrapper_can_change_the_environment
            && !global_options.iter().any(|word| {
                let option = self.text(&word.byte_range);
                ["-C", "--git-dir", "--work-tree"]
                    .iter()
                    .any(|names_a_directory| option.starts_with(names_a_directory))
            });
        match subcommand {
            "push"
                if !configures_a_connection
                    && self.pushes_with_the_job_token(
                        options_and_operands,
                        &operands,
                        is_in_the_checkout,
                    ) =>
            {
                self.needs.add(PermissionScope::Contents, AccessRank::Write);
            }
            "remote" if !operands.is_empty() => {
                let origin_gets_the_job_token = is_in_the_checkout
                    && matches!(
                        operands.as_slice(),
                        [action, remote, address]
                            if matches!(action.static_text.as_deref(), Some("add" | "set-url"))
                                && remote.static_text.as_deref() == Some("origin")
                                && self.is_the_own_repository_with_the_job_token(address)
                    );
                if origin_gets_the_job_token {
                    self.credentials.git = Some(GitCredentials::JobTokenForTheOwnRepository);
                } else {
                    self.doubt_the_remotes();
                }
            }
            "config" | "credential" if configures_a_connection => self.doubt_the_remotes(),
            "clone" => {
                self.credentials
                    .github_command_line_can_work_on_another_repository = true;
            }
            _ => {}
        }
    }

    fn doubt_the_remotes(&mut self) {
        self.credentials.git = Some(GitCredentials::NotShownByTheFile);
        self.credentials
            .github_command_line_can_work_on_another_repository = true;
    }

    fn is_the_own_repository_with_the_job_token(&self, address: &ShellCommandWord) -> bool {
        text_before_the_own_repository(self.text(&address.byte_range))
            .is_some_and(|before| is_the_address_of_github(&before))
            && self.holds_the_job_token(&address.byte_range)
    }

    /// Without an address only `origin` counts, the remote that `actions/checkout` makes.
    fn pushes_with_the_job_token(
        &self,
        options_and_operands: &[ShellCommandWord],
        operands: &[&ShellCommandWord],
        is_in_the_checkout: bool,
    ) -> bool {
        let an_option_names_the_repository = options_and_operands
            .iter()
            .any(|word| self.text(&word.byte_range).starts_with("--repo"));
        let has_the_kept_credentials = is_in_the_checkout
            && !an_option_names_the_repository
            && self.credentials.git == Some(GitCredentials::JobTokenForTheOwnRepository);
        let Some(remote) = operands.first() else {
            return has_the_kept_credentials;
        };
        if remote.static_text.as_deref() == Some("origin") {
            return has_the_kept_credentials;
        }
        self.is_the_own_repository_with_the_job_token(remote)
            || has_the_kept_credentials
                && text_before_the_own_repository(self.text(&remote.byte_range)).is_some_and(
                    |before| !before.contains('@') && is_the_address_of_github(&before),
                )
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
        let texts: Vec<&str> = arguments
            .iter()
            .map(|word| self.text(&word.byte_range))
            .collect();
        if subcommands.contains(&"login") {
            let names_the_github_registry = texts.iter().any(|text| text.contains("ghcr.io"));
            let password_is_the_job_token = self.input_is_the_job_token(command)
                || arguments
                    .iter()
                    .any(|word| self.holds_the_job_token(&word.byte_range));
            if names_the_github_registry || arguments.iter().any(|word| word.static_text.is_none())
            {
                self.credentials
                    .job_token_opens_the_github_container_registry =
                    names_the_github_registry && password_is_the_job_token;
            }
            return;
        }
        let (access, images) = if subcommands.contains(&"push") {
            (AccessRank::Write, texts)
        } else if subcommands.contains(&"pull") {
            (AccessRank::Read, texts)
        } else if subcommands.contains(&"build") && texts.contains(&"--push") {
            let tags = texts.iter().enumerate().filter_map(|(index, text)| {
                let follows_the_option = index > 0 && matches!(texts[index - 1], "-t" | "--tag");
                text.strip_prefix("--tag=")
                    .or_else(|| follows_the_option.then_some(*text))
            });
            (AccessRank::Write, tags.collect())
        } else {
            return;
        };
        if self
            .credentials
            .job_token_opens_the_github_container_registry
            && images.into_iter().any(is_on_the_github_container_registry)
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

fn is_on_the_github_container_registry(image: &str) -> bool {
    let name = image.trim_matches(['"', '\'']);
    let name = name
        .split_once("://")
        .map_or(name, |(_transport, name)| name);
    name.starts_with("ghcr.io/")
}

/// What stands before `$GITHUB_REPOSITORY` or `github.repository`, such as `https://github.com/`,
/// in a text that names the repository of the workflow or its wiki.
fn text_before_the_own_repository(text: &str) -> Option<String> {
    let written = text.replace([' ', '"', '\'', '$', '{', '}'], "");
    ["GITHUB_REPOSITORY", "github.repository"]
        .iter()
        .find_map(|name| {
            let (before, after) = written.split_once(name)?;
            let after = after.strip_prefix(".wiki").unwrap_or(after);
            let after = after.strip_prefix(".git").unwrap_or(after);
            (after.is_empty() || after.starts_with('/')).then(|| before.to_owned())
        })
}

fn is_the_address_of_github(before_the_repository: &str) -> bool {
    let address = before_the_repository
        .split_once("://")
        .map_or(before_the_repository, |(_scheme, address)| address);
    let host = address
        .rsplit_once('@')
        .map_or(address, |(_credentials, host)| host);
    ["github.com/", "GITHUB_SERVER_URL/", "github.server_url/"].contains(&host)
}

/// The options before the subcommand of `git`, the subcommand and the words after it.
/// `-c <name>=<value>` and `-C <directory>` take a value there.
fn subcommand_of_git(
    arguments: &[ShellCommandWord],
) -> Option<(&[ShellCommandWord], &str, &[ShellCommandWord])> {
    let mut index = 0;
    loop {
        match arguments.get(index)?.static_text.as_deref()? {
            "-c" | "-C" => index += 2,
            option if option.starts_with('-') => index += 1,
            subcommand => return Some((&arguments[..index], subcommand, &arguments[index + 1..])),
        }
    }
}
