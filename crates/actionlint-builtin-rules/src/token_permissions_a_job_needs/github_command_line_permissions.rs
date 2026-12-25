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
/// The query asks for the check runs, the statuses and the workflow of each check run. With
/// `checks: read` and `statuses: read` the command `gh pr checks` failed with "Resource not
/// accessible by integration" at `checkSuite.workflowRun`.
///
/// - the query: [`query_builder.go`, lines 232 to 262][query]
/// - the failed run: [run 50063867462][failed-run] in [camunda/pr-review-agent#65][report]
///
/// [query]: https://github.com/cli/cli/blob/0c8853fe5d5b5ec65e967daaf026b1f8ea130771/api/query_builder.go#L232-L262
/// [failed-run]: https://github.com/camunda/pr-review-agent-sandbox/actions/runs/50063867462
/// [report]: https://github.com/camunda/pr-review-agent/issues/65
const READ_THE_CHECKS_OF_A_PULL_REQUEST: &[Permission] = &[
    (PermissionScope::Actions, AccessRank::Read),
    (PermissionScope::Checks, AccessRank::Read),
    (PermissionScope::PullRequests, AccessRank::Read),
    (PermissionScope::Statuses, AccessRank::Read),
];

/// The permissions of `gh <group> <command>`, and none for a command outside this table.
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
pub(crate) fn permissions_of_github_command(group: &str, command: &str) -> &'static [Permission] {
    match (group, command) {
        ("attestation", "download" | "verify") => READ_ATTESTATIONS,
        ("cache", "list" | "ls") => READ_ACTIONS,
        ("cache", "delete") => WRITE_ACTIONS,
        ("issue", "list" | "ls" | "status" | "view") => READ_ISSUES,
        (
            "issue",
            "close" | "comment" | "create" | "new" | "edit" | "lock" | "pin" | "reopen" | "unlock"
            | "unpin",
        ) => WRITE_ISSUES,
        ("label", "list" | "ls") => READ_ISSUES,
        ("label", "clone" | "create" | "delete" | "edit") => WRITE_ISSUES,
        ("pr", "diff" | "list" | "ls" | "view") => READ_PULL_REQUESTS,
        ("pr", "checks") => READ_THE_CHECKS_OF_A_PULL_REQUEST,
        ("pr", "checkout" | "co") => CHECK_OUT_A_PULL_REQUEST,
        (
            "pr",
            "close" | "comment" | "create" | "new" | "edit" | "lock" | "ready" | "reopen"
            | "review" | "unlock",
        ) => WRITE_PULL_REQUESTS,
        ("pr", "merge" | "update-branch") => WRITE_CONTENTS_AND_PULL_REQUESTS,
        ("release", "download" | "list" | "ls" | "view") => READ_CONTENTS,
        ("release", "create" | "new" | "delete" | "delete-asset" | "edit" | "upload") => {
            WRITE_CONTENTS
        }
        ("run", "download" | "list" | "ls" | "view" | "watch") => READ_ACTIONS,
        ("run", "cancel" | "delete" | "rerun") => WRITE_ACTIONS,
        ("workflow", "list" | "ls" | "view") => READ_ACTIONS,
        ("workflow", "disable" | "enable" | "run") => WRITE_ACTIONS,
        _ => &[],
    }
}
