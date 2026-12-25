use actionlint_workflow_documents::model::PermissionScope;

use crate::permission_levels::AccessRank;

/// When a permission counts for one use of an action. An input written as an expression may hold
/// any value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PermissionCondition {
    EveryUse,
    InputMayBeTrue(&'static str),
    InputIsGiven(&'static str),
    InputIsMissing(&'static str),
    InputHoldsAnotherValueThan(&'static str, &'static str),
    FirstInputIsGivenAndSecondIsMissing(&'static str, &'static str),
    WorkflowRunsOnPullRequests,
    GitCredentialsHoldTheJobToken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PublishedPermission {
    pub(crate) scope: PermissionScope,
    pub(crate) access: AccessRank,
    pub(crate) condition: PermissionCondition,
}

impl PublishedPermission {
    const fn read(scope: PermissionScope) -> Self {
        Self {
            scope,
            access: AccessRank::Read,
            condition: PermissionCondition::EveryUse,
        }
    }

    const fn write(scope: PermissionScope) -> Self {
        Self {
            scope,
            access: AccessRank::Write,
            condition: PermissionCondition::EveryUse,
        }
    }

    const fn when(self, condition: PermissionCondition) -> Self {
        Self { condition, ..self }
    }
}

/// The permissions that one action asks for, and the input that can hold another token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PublishedActionPermissions {
    pub(crate) action: &'static str,
    pub(crate) token_input: Option<&'static str>,
    pub(crate) permissions: &'static [PublishedPermission],
}

impl PublishedActionPermissions {
    const fn of(action: &'static str, permissions: &'static [PublishedPermission]) -> Self {
        Self {
            action,
            token_input: None,
            permissions,
        }
    }

    const fn with_token_input(self, input: &'static str) -> Self {
        Self {
            token_input: Some(input),
            ..self
        }
    }
}

pub(crate) fn published_permissions_of(
    action: &str,
) -> Option<&'static PublishedActionPermissions> {
    PUBLISHED_ACTION_PERMISSIONS
        .iter()
        .find(|published| published.action == action)
}

pub(crate) fn uses_the_token_only_for_public_downloads_or_never(action: &str) -> bool {
    ACTIONS_WITHOUT_ACCESS_TO_THE_REPOSITORY.contains(&action)
}

/// These actions need no permission of the job token. Some have a token input for the rate limit
/// of downloads from public repositories, and the cache and artifact actions use the runtime token
/// of the run.
///
/// - `actions/setup-node` and the other setup actions: [`README.md`, lines 70 to 73][setup-node]
/// - `sigstore/cosign-installer`: [`README.md`, line 83][cosign-installer]
/// - `actions/download-artifact` without `github-token`: [`README.md`, line 289][download-artifact]
///
/// [setup-node]: https://github.com/actions/setup-node/blob/ebcb37d84df9ac7f6d8499870d7b519060d3c7f1/README.md#L70-L73
/// [cosign-installer]: https://github.com/sigstore/cosign-installer/blob/881c63bd87e38389154debd8331404ce7ca8a3ab/README.md#L83
/// [download-artifact]: https://github.com/actions/download-artifact/blob/9000827ccba6bdab643e8b6fd33ac0654aef8333/README.md#L289
const ACTIONS_WITHOUT_ACCESS_TO_THE_REPOSITORY: &[&str] = &[
    "actions/cache",
    "actions/cache/restore",
    "actions/cache/save",
    "actions/setup-dotnet",
    "actions/setup-go",
    "actions/setup-java",
    "actions/setup-node",
    "actions/setup-python",
    "actions/upload-artifact",
    "actions/upload-artifact/merge",
    "actions/upload-pages-artifact",
    "astral-sh/setup-uv",
    "denoland/setup-deno",
    "docker/metadata-action",
    "docker/setup-buildx-action",
    "docker/setup-qemu-action",
    "dtolnay/rust-toolchain",
    "jdx/mise-action",
    "oven-sh/setup-bun",
    "pnpm/action-setup",
    "ruby/setup-ruby",
    "sigstore/cosign-installer",
    "swatinem/rust-cache",
    "taiki-e/install-action",
];

/// The names are in lower case, as GitHub compares them without case.
///
/// - `actions/attest`, which `actions/attest-build-provenance` and `actions/attest-sbom` call:
///   [`README.md`, lines 64 to 76][attest], and [lines 148 to 152][attest-storage-record] for the
///   storage record
/// - `actions/configure-pages` reads the Pages site: [permissions of the REST API][rest-pages]
/// - `actions/create-github-app-token`: [`README.md`, line 46][create-github-app-token]
/// - `actions/delete-package-versions`: [`README.md`, lines 88 to 95][delete-package-versions]
/// - `actions/dependency-review-action`: [`README.md`, lines 65 to 66][dependency-review-action]
///   and [line 127][dependency-review-comment]
/// - `actions/deploy-pages`: [`README.md`, lines 76 to 78][deploy-pages]
/// - `actions/download-artifact` from another run: [`README.md`, line 296][download-artifact]
/// - `actions/first-interaction`: [`README.md`, lines 39 to 41][first-interaction]
/// - `actions/labeler`: [`README.md`, lines 261 to 263][labeler]
/// - `actions/stale`: [`README.md`, lines 32 to 36][stale]
/// - `aws-actions/configure-aws-credentials`: [`README.md`, lines 56 to 58][aws]
/// - `azure/login`: [`README.md`, line 329][azure-login]
/// - `changesets/action`: [`README.md`, lines 25 to 28][changesets]
/// - `codecov/codecov-action`: [`README.md`, lines 123 to 127][codecov]
/// - `dorny/paths-filter`: [`README.md`, line 23][paths-filter]
/// - `github/codeql-action`: [`README.md`, line 41][codeql-action]
/// - `golangci/golangci-lint-action`: [`README.md`, lines 648 to 655][golangci-lint]
/// - `google-github-actions/auth`: [`README.md`, lines 55 to 58][google-auth]
/// - `googleapis/release-please-action`: [`README.md`, lines 121 to 127][release-please]
/// - `jamesives/github-pages-deploy-action`: [`README.md`, lines 74 to 78][github-pages-deploy]
/// - `marocchino/sticky-pull-request-comment`: [`README.md`, lines 10 to 14][sticky-comment]
/// - `ncipollo/release-action`: [`README.md`, line 45][release-action]
/// - `peaceiris/actions-gh-pages`: [`README.md`, lines 588 to 592][gh-pages]
/// - `peter-evans/create-or-update-comment`: [`README.md`, line 54][create-comment]
/// - `peter-evans/create-pull-request`: [`README.md`, lines 84 to 88][create-pull-request]
/// - `pypa/gh-action-pypi-publish`: [`README.md`, lines 58 to 70][pypi-publish]
/// - `release-drafter/release-drafter`: [`README.md`, lines 27 to 30][release-drafter]
/// - `rust-lang/crates-io-auth-action`: [`README.md`, lines 37 to 41][crates-io-auth]
/// - `softprops/action-gh-release`: [`README.md`, lines 544 to 549][gh-release]
/// - `stefanzweifel/git-auto-commit-action`: [`README.md`, line 23][git-auto-commit]
///
/// [attest]: https://github.com/actions/attest/blob/8328c6e79c9e5a3aad215ba0398509307198c365/README.md#L64-L76
/// [attest-storage-record]: https://github.com/actions/attest/blob/8328c6e79c9e5a3aad215ba0398509307198c365/README.md#L148-L152
/// [rest-pages]: https://docs.github.com/en/rest/authentication/permissions-required-for-github-apps#repository-permissions-for-pages
/// [create-github-app-token]: https://github.com/actions/create-github-app-token/blob/fb0797294328306dc0f5b538cf6e30e37198ed31/README.md#L46
/// [delete-package-versions]: https://github.com/actions/delete-package-versions/blob/4dbb860504f6d0cde296a192842138c03915746a/README.md#L88-L95
/// [dependency-review-action]: https://github.com/actions/dependency-review-action/blob/d97f3e68362906bfaac5f3aae155655d0ee17f4b/README.md#L65-L66
/// [dependency-review-comment]: https://github.com/actions/dependency-review-action/blob/d97f3e68362906bfaac5f3aae155655d0ee17f4b/README.md#L127
/// [deploy-pages]: https://github.com/actions/deploy-pages/blob/368f82528645a54fb793d4d04e342629a3f51346/README.md#L76-L78
/// [download-artifact]: https://github.com/actions/download-artifact/blob/9000827ccba6bdab643e8b6fd33ac0654aef8333/README.md#L296
/// [first-interaction]: https://github.com/actions/first-interaction/blob/a1db7729b356323c7988c20ed6f0d33fe31297be/README.md#L39-L41
/// [labeler]: https://github.com/actions/labeler/blob/720a775701cf71475f3dc6170f56983c53e560da/README.md#L261-L263
/// [stale]: https://github.com/actions/stale/blob/ec121ca3e788b11c50bc075404c40757da46c68b/README.md#L32-L36
/// [aws]: https://github.com/aws-actions/configure-aws-credentials/blob/d862ab49705287480520a58d4b84bba8051c1a21/README.md#L56-L58
/// [azure-login]: https://github.com/Azure/login/blob/3c9cd905ed9691489eaacc9398f496d73ab95864/README.md#L329
/// [changesets]: https://github.com/changesets/action/blob/d348dfa6b55e6682dbb0b6032f6eb5fda63ff73b/README.md#L25-L28
/// [codecov]: https://github.com/codecov/codecov-action/blob/84b928902c8a96b3233d9019a0c1384c2a593d32/README.md#L123-L127
/// [paths-filter]: https://github.com/dorny/paths-filter/blob/f3360c560367c9daf72b88c0e6164162034c5721/README.md#L23
/// [codeql-action]: https://github.com/github/codeql-action/blob/43823006c2d6e078f030f23b810e689de02a1268/README.md#L41
/// [golangci-lint]: https://github.com/golangci/golangci-lint-action/blob/cc093231b8ee9ab1ca0dcfd8cd421bed99bc4d2d/README.md#L648-L655
/// [google-auth]: https://github.com/google-github-actions/auth/blob/9f7340860df7cdfaba9f643d21e26ff0024a5e77/README.md#L55-L58
/// [release-please]: https://github.com/googleapis/release-please-action/blob/27f1e904f8f8f51ba798e71484ab92895a74d0dc/README.md#L121-L127
/// [github-pages-deploy]: https://github.com/JamesIves/github-pages-deploy-action/blob/14faa03ac996141518439836d2c8d7b6552d20f9/README.md#L74-L78
/// [sticky-comment]: https://github.com/marocchino/sticky-pull-request-comment/blob/9fa5d1199a1ac3056843e8f06e5ccebbd5574082/README.md#L10-L14
/// [release-action]: https://github.com/ncipollo/release-action/blob/4197432cf2a5d841d2b2bd8b3dff50ec1284542b/README.md#L45
/// [gh-pages]: https://github.com/peaceiris/actions-gh-pages/blob/ee11634fc5021842bfe723f9857cbc7858220a39/README.md#L588-L592
/// [create-comment]: https://github.com/peter-evans/create-or-update-comment/blob/ee1792e7f5fa94c6de14b15cce9615664734c35d/README.md#L54
/// [create-pull-request]: https://github.com/peter-evans/create-pull-request/blob/e5b5aa8e18f676760a46ca8f5678522165749f77/README.md#L84-L88
/// [pypi-publish]: https://github.com/pypa/gh-action-pypi-publish/blob/291acab77c1c711c0667da4695ad2f428dcf00f3/README.md#L58-L70
/// [release-drafter]: https://github.com/release-drafter/release-drafter/blob/cce41fd68732e511269b4d713cc9000d8c09e3de/README.md#L27-L30
/// [crates-io-auth]: https://github.com/rust-lang/crates-io-auth-action/blob/1c0b74064207b121c656e503307dd9efbf11d4b3/README.md#L37-L41
/// [gh-release]: https://github.com/softprops/action-gh-release/blob/68548d16fef1848a358cdd0ebde4a2d4e623b261/README.md#L544-L549
/// [git-auto-commit]: https://github.com/stefanzweifel/git-auto-commit-action/blob/f62d71e9bfe19036a90be3d1bf7230c28609d267/README.md#L23
const PUBLISHED_ACTION_PERMISSIONS: &[PublishedActionPermissions] = &[
    PublishedActionPermissions::of("actions/attest", ATTESTATION).with_token_input("github-token"),
    PublishedActionPermissions::of("actions/attest-build-provenance", ATTESTATION)
        .with_token_input("github-token"),
    PublishedActionPermissions::of("actions/attest-sbom", ATTESTATION)
        .with_token_input("github-token"),
    PublishedActionPermissions::of(
        "actions/configure-pages",
        &[
            PublishedPermission::read(PermissionScope::Pages),
            PublishedPermission::write(PermissionScope::Pages)
                .when(PermissionCondition::InputMayBeTrue("enablement")),
        ],
    )
    .with_token_input("token"),
    PublishedActionPermissions::of(
        "actions/create-github-app-token",
        &[PublishedPermission::write(PermissionScope::IdToken)
            .when(PermissionCondition::InputIsMissing("private-key"))],
    ),
    PublishedActionPermissions::of(
        "actions/delete-package-versions",
        &[PublishedPermission::write(PermissionScope::Packages)],
    )
    .with_token_input("token"),
    PublishedActionPermissions::of(
        "actions/dependency-review-action",
        &[
            PublishedPermission::read(PermissionScope::Contents),
            PublishedPermission::write(PermissionScope::PullRequests).when(
                PermissionCondition::InputHoldsAnotherValueThan("comment-summary-in-pr", "never"),
            ),
        ],
    )
    .with_token_input("repo-token"),
    PublishedActionPermissions::of(
        "actions/deploy-pages",
        &[
            PublishedPermission::write(PermissionScope::Pages),
            PublishedPermission::write(PermissionScope::IdToken),
        ],
    )
    .with_token_input("token"),
    PublishedActionPermissions::of(
        "actions/download-artifact",
        &[PublishedPermission::read(PermissionScope::Actions)
            .when(PermissionCondition::InputIsGiven("github-token"))],
    )
    .with_token_input("github-token"),
    PublishedActionPermissions::of("actions/first-interaction", ISSUES_AND_PULL_REQUESTS)
        .with_token_input("repo_token"),
    PublishedActionPermissions::of(
        "actions/labeler",
        &[
            PublishedPermission::read(PermissionScope::Contents),
            PublishedPermission::write(PermissionScope::PullRequests),
        ],
    )
    .with_token_input("repo-token"),
    PublishedActionPermissions::of(
        "actions/stale",
        &[
            PublishedPermission::write(PermissionScope::Actions),
            PublishedPermission::write(PermissionScope::Contents)
                .when(PermissionCondition::InputMayBeTrue("delete-branch")),
            PublishedPermission::write(PermissionScope::Issues),
            PublishedPermission::write(PermissionScope::PullRequests),
        ],
    )
    .with_token_input("repo-token"),
    PublishedActionPermissions::of(
        "aws-actions/configure-aws-credentials",
        &[PublishedPermission::write(PermissionScope::IdToken).when(
            PermissionCondition::FirstInputIsGivenAndSecondIsMissing(
                "role-to-assume",
                "aws-access-key-id",
            ),
        )],
    ),
    PublishedActionPermissions::of(
        "azure/login",
        &[PublishedPermission::write(PermissionScope::IdToken).when(
            PermissionCondition::FirstInputIsGivenAndSecondIsMissing("client-id", "creds"),
        )],
    ),
    PublishedActionPermissions::of("changesets/action", CONTENTS_AND_PULL_REQUESTS)
        .with_token_input("github-token"),
    PublishedActionPermissions::of(
        "codecov/codecov-action",
        &[PublishedPermission::write(PermissionScope::IdToken)
            .when(PermissionCondition::InputMayBeTrue("use_oidc"))],
    ),
    PublishedActionPermissions::of(
        "dorny/paths-filter",
        &[PublishedPermission::read(PermissionScope::PullRequests)
            .when(PermissionCondition::WorkflowRunsOnPullRequests)],
    )
    .with_token_input("token"),
    PublishedActionPermissions::of("github/codeql-action/analyze", CODE_SCANNING)
        .with_token_input("token"),
    PublishedActionPermissions::of("github/codeql-action/autobuild", CODE_SCANNING)
        .with_token_input("token"),
    PublishedActionPermissions::of("github/codeql-action/init", CODE_SCANNING)
        .with_token_input("token"),
    PublishedActionPermissions::of("github/codeql-action/upload-sarif", CODE_SCANNING)
        .with_token_input("token"),
    PublishedActionPermissions::of(
        "golangci/golangci-lint-action",
        &[
            PublishedPermission::read(PermissionScope::Contents),
            PublishedPermission::read(PermissionScope::PullRequests)
                .when(PermissionCondition::InputMayBeTrue("only-new-issues")),
        ],
    )
    .with_token_input("github-token"),
    PublishedActionPermissions::of(
        "google-github-actions/auth",
        &[PublishedPermission::write(PermissionScope::IdToken).when(
            PermissionCondition::InputIsGiven("workload_identity_provider"),
        )],
    ),
    PublishedActionPermissions::of(
        "googleapis/release-please-action",
        &[
            PublishedPermission::write(PermissionScope::Contents),
            PublishedPermission::write(PermissionScope::Issues),
            PublishedPermission::write(PermissionScope::PullRequests),
        ],
    )
    .with_token_input("token"),
    PublishedActionPermissions::of(
        "jamesives/github-pages-deploy-action",
        &[PublishedPermission::write(PermissionScope::Contents)
            .when(PermissionCondition::InputIsMissing("ssh-key"))],
    )
    .with_token_input("token"),
    PublishedActionPermissions::of(
        "marocchino/sticky-pull-request-comment",
        &[PublishedPermission::write(PermissionScope::PullRequests)],
    )
    .with_token_input("github_token"),
    PublishedActionPermissions::of(
        "ncipollo/release-action",
        &[
            PublishedPermission::write(PermissionScope::Contents),
            PublishedPermission::write(PermissionScope::Discussions)
                .when(PermissionCondition::InputIsGiven("discussioncategory")),
        ],
    )
    .with_token_input("token"),
    PublishedActionPermissions::of(
        "peaceiris/actions-gh-pages",
        &[PublishedPermission::write(PermissionScope::Contents)
            .when(PermissionCondition::InputIsGiven("github_token"))],
    )
    .with_token_input("github_token"),
    PublishedActionPermissions::of(
        "peter-evans/create-or-update-comment",
        ISSUES_AND_PULL_REQUESTS,
    )
    .with_token_input("token"),
    PublishedActionPermissions::of(
        "peter-evans/create-pull-request",
        CONTENTS_AND_PULL_REQUESTS,
    )
    .with_token_input("token"),
    PublishedActionPermissions::of(
        "pypa/gh-action-pypi-publish",
        &[PublishedPermission::write(PermissionScope::IdToken)
            .when(PermissionCondition::InputIsMissing("password"))],
    ),
    PublishedActionPermissions::of(
        "release-drafter/release-drafter",
        &[
            PublishedPermission::write(PermissionScope::Contents),
            PublishedPermission::read(PermissionScope::PullRequests),
        ],
    )
    .with_token_input("token"),
    PublishedActionPermissions::of(
        "rust-lang/crates-io-auth-action",
        &[PublishedPermission::write(PermissionScope::IdToken)],
    ),
    PublishedActionPermissions::of(
        "softprops/action-gh-release",
        &[
            PublishedPermission::write(PermissionScope::Contents),
            PublishedPermission::write(PermissionScope::Discussions).when(
                PermissionCondition::InputIsGiven("discussion_category_name"),
            ),
        ],
    )
    .with_token_input("token"),
    PublishedActionPermissions::of(
        "stefanzweifel/git-auto-commit-action",
        &[PublishedPermission::write(PermissionScope::Contents)
            .when(PermissionCondition::GitCredentialsHoldTheJobToken)],
    ),
];

const ATTESTATION: &[PublishedPermission] = &[
    PublishedPermission::write(PermissionScope::IdToken),
    PublishedPermission::write(PermissionScope::Attestations),
    PublishedPermission::write(PermissionScope::ArtifactMetadata)
        .when(PermissionCondition::InputMayBeTrue("push-to-registry")),
    PublishedPermission::write(PermissionScope::Packages)
        .when(PermissionCondition::InputMayBeTrue("push-to-registry")),
];

const CODE_SCANNING: &[PublishedPermission] = &[
    PublishedPermission::read(PermissionScope::Contents),
    PublishedPermission::write(PermissionScope::SecurityEvents),
];

const CONTENTS_AND_PULL_REQUESTS: &[PublishedPermission] = &[
    PublishedPermission::write(PermissionScope::Contents),
    PublishedPermission::write(PermissionScope::PullRequests),
];

const ISSUES_AND_PULL_REQUESTS: &[PublishedPermission] = &[
    PublishedPermission::write(PermissionScope::Issues),
    PublishedPermission::write(PermissionScope::PullRequests),
];
