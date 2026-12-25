use actionlint_workflow_documents::model::PermissionScope;

use crate::permission_levels::AccessRank;

type Permission = (PermissionScope, AccessRank);

const READ_ACTIONS: &[Permission] = &[(PermissionScope::Actions, AccessRank::Read)];
const WRITE_ACTIONS: &[Permission] = &[(PermissionScope::Actions, AccessRank::Write)];
const READ_ATTESTATIONS: &[Permission] = &[(PermissionScope::Attestations, AccessRank::Read)];
const READ_CONTENTS: &[Permission] = &[(PermissionScope::Contents, AccessRank::Read)];
const WRITE_CONTENTS: &[Permission] = &[(PermissionScope::Contents, AccessRank::Write)];
const READ_ISSUES: &[Permission] = &[(PermissionScope::Issues, AccessRank::Read)];
const WRITE_ISSUES: &[Permission] = &[(PermissionScope::Issues, AccessRank::Write)];
const READ_PULL_REQUESTS: &[Permission] = &[(PermissionScope::PullRequests, AccessRank::Read)];
const WRITE_PULL_REQUESTS: &[Permission] = &[(PermissionScope::PullRequests, AccessRank::Write)];
const CHECK_OUT_A_PULL_REQUEST: &[Permission] = &[
    (PermissionScope::Contents, AccessRank::Read),
    (PermissionScope::PullRequests, AccessRank::Read),
];
const WRITE_CONTENTS_AND_PULL_REQUESTS: &[Permission] = &[
    (PermissionScope::Contents, AccessRank::Write),
    (PermissionScope::PullRequests, AccessRank::Write),
];
const START_A_DISCUSSION: &[Permission] = &[(PermissionScope::Discussions, AccessRank::Write)];
const READ_THE_CHECKS_OF_A_PULL_REQUEST: &[Permission] = &[
    (PermissionScope::Checks, AccessRank::Read),
    (PermissionScope::PullRequests, AccessRank::Read),
    (PermissionScope::Statuses, AccessRank::Read),
];

/// An option that makes a command call one more endpoint.
///
/// - `gh pr close --delete-branch`: [`gh pr close`][close]
/// - `gh release create --discussion-category`: [`gh release create`][create]
/// - `gh workflow view --yaml` reads the file of the workflow: [`gh workflow view`][view]
///
/// [close]: https://cli.github.com/manual/gh_pr_close
/// [create]: https://cli.github.com/manual/gh_release_create
/// [view]: https://cli.github.com/manual/gh_workflow_view
pub(crate) fn permissions_of_a_github_command_option(
    group: &str,
    command: &str,
    option: &str,
) -> &'static [Permission] {
    let is = |short: &str, long: &str| {
        let name = option.split_once('=').map_or(option, |(name, _)| name);
        name == long || !short.is_empty() && option.starts_with(short)
    };
    match (group, command) {
        ("pr", "close") if is("-d", "--delete-branch") => WRITE_CONTENTS,
        ("release", "create" | "new" | "edit") if is("", "--discussion-category") => {
            START_A_DISCUSSION
        }
        ("workflow", "view") if is("-y", "--yaml") => READ_CONTENTS,
        _ => &[],
    }
}

/// The permissions of `gh <group> <command>`, or `None` for a command outside this table.
///
/// Each entry follows the REST endpoint that the command stands for, such as
/// `POST /repos/{owner}/{repo}/releases` for `gh release create`.
///
/// - the endpoints of each permission: [permissions of the REST API][rest-permissions]
/// - `gh pr merge` in a workflow with `contents: write` and `pull-requests: write`:
///   [Automating Dependabot with GitHub Actions][merge]
/// - `gh pr update-branch` also writes the contents: [Update a pull request branch][update-branch]
///
/// [rest-permissions]: https://docs.github.com/en/rest/authentication/permissions-required-for-github-apps
/// [merge]: https://docs.github.com/en/code-security/dependabot/working-with-dependabot/automating-dependabot-with-github-actions#enabling-automerge-on-a-pull-request
/// [update-branch]: https://docs.github.com/en/rest/pulls/pulls#update-a-pull-request-branch
pub(crate) fn permissions_of_github_command(
    group: &str,
    command: Option<&str>,
) -> Option<&'static [Permission]> {
    let command = match (group, command) {
        (
            "alias" | "auth" | "completion" | "config" | "extension" | "help" | "version"
            | "--version" | "--help",
            _,
        ) => return Some(&[]),
        (_, command) => command?,
    };
    match (group, command) {
        ("attestation", "download" | "verify") => Some(READ_ATTESTATIONS),
        ("cache", "list" | "ls") => Some(READ_ACTIONS),
        ("cache", "delete") => Some(WRITE_ACTIONS),
        ("issue", "list" | "ls" | "status" | "view") => Some(READ_ISSUES),
        (
            "issue",
            "close" | "comment" | "create" | "new" | "edit" | "lock" | "pin" | "reopen" | "unlock"
            | "unpin",
        ) => Some(WRITE_ISSUES),
        ("label", "list" | "ls") => Some(READ_ISSUES),
        ("label", "clone" | "create" | "delete" | "edit") => Some(WRITE_ISSUES),
        ("pr", "diff" | "list" | "ls" | "view") => Some(READ_PULL_REQUESTS),
        ("pr", "checks") => Some(READ_THE_CHECKS_OF_A_PULL_REQUEST),
        ("pr", "checkout" | "co") => Some(CHECK_OUT_A_PULL_REQUEST),
        (
            "pr",
            "close" | "comment" | "create" | "new" | "edit" | "lock" | "ready" | "reopen"
            | "review" | "unlock",
        ) => Some(WRITE_PULL_REQUESTS),
        ("pr", "merge" | "update-branch") => Some(WRITE_CONTENTS_AND_PULL_REQUESTS),
        ("release", "download" | "list" | "ls" | "view") => Some(READ_CONTENTS),
        ("release", "create" | "new" | "delete" | "delete-asset" | "edit" | "upload") => {
            Some(WRITE_CONTENTS)
        }
        ("run", "download" | "list" | "ls" | "view" | "watch") => Some(READ_ACTIONS),
        ("run", "cancel" | "delete" | "rerun") => Some(WRITE_ACTIONS),
        ("workflow", "list" | "ls" | "view") => Some(READ_ACTIONS),
        ("workflow", "disable" | "enable" | "run") => Some(WRITE_ACTIONS),
        _ => None,
    }
}
