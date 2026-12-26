use std::collections::HashSet;

use actionlint_project_model::runner_inventory_and_support_lifecycle::CalendarDate;
use actionlint_project_model::runner_inventory_and_support_lifecycle::InventoryFreshness;
use actionlint_project_model::runner_inventory_and_support_lifecycle::InventoryRunner;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerCapability;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerHostingKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerInventory;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerOperatingSystemKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerSupportCatalog;
use actionlint_project_model::runner_inventory_and_support_lifecycle::RunnerSupportPolicy;
use actionlint_project_model::runner_inventory_and_support_lifecycle::ServerVersion;
use actionlint_project_model::runner_inventory_and_support_lifecycle::ServiceKind;
use actionlint_project_model::runner_inventory_and_support_lifecycle::ServiceScope;
use actionlint_project_model::runner_inventory_and_support_lifecycle::SupportChange;
use actionlint_project_model::runner_inventory_and_support_lifecycle::SupportState;
use actionlint_project_model::runner_inventory_and_support_lifecycle::normalized_architecture;
use serde::Deserialize;

use crate::configuration::strict_json::JsonNode;
use crate::configuration::strict_json::JsonShapeProblem;
use crate::configuration::strict_json::Shape;
use crate::configuration::strict_json::conformed;
use crate::configuration::strict_json::parsed;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunnerSnapshotPart {
    Snapshot,
    Inventory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunnerSupportPolicyDefect {
    InvalidIdentifierOrDescription,
    InvalidUrl,
    InvalidServiceKind,
    VersionBoundsWithoutEnterpriseServer,
    InvalidServiceVersion,
    EmptyVersionRange,
    TooManyEntries,
    InvalidHosting,
    InvalidOperatingSystem,
    InvalidArchitecture,
    InvalidInitialState,
    InvalidChange,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RunnerSnapshotProblem {
    Undecodable {
        part: RunnerSnapshotPart,
        problem: JsonShapeProblem,
    },
    InvalidFreshness {
        freshness: String,
    },
    ScopeMismatch {
        snapshot_scope: String,
        requested_scope: String,
    },
    MissingRunners,
    EmptyOrDuplicateRunnerName {
        name: String,
    },
    InvalidRunnerHosting {
        runner: String,
        hosting: String,
    },
    InvalidRunnerOperatingSystem {
        runner: String,
        operating_system: String,
    },
    InvalidRunnerCaseSensitivity {
        runner: String,
        case_sensitivity: String,
    },
    EmptyRunnerLabel {
        runner: String,
    },
    InvalidSupportCatalogIdentity,
    InvalidSupportCatalogFreshness {
        freshness: String,
    },
    InvalidSupportPolicy {
        policy: String,
        defect: RunnerSupportPolicyDefect,
    },
}

const TEXT: Shape = Shape::Text;

const SNAPSHOT: Shape = Shape::Object(&[
    ("scope", Shape::Text),
    ("obtained_at", Shape::Text),
    ("freshness", Shape::Text),
    ("complete", Shape::Boolean),
]);

const RUNNER: Shape = Shape::Object(&[
    ("hosting", Shape::Text),
    ("name", Shape::Text),
    ("labels", Shape::ListOf(&TEXT)),
    ("group", Shape::Text),
    ("os", Shape::Text),
    ("architecture", Shape::Text),
    ("default_shell", Shape::Text),
    ("case_sensitivity", Shape::Text),
    ("sh_is_dash", Shape::Boolean),
    ("ephemeral", Shape::Boolean),
]);

const RUNNERS: Shape = Shape::ListOf(&RUNNER);

const SUPPORT_CHANGE: Shape = Shape::Object(&[("on", Shape::Text), ("state", Shape::Text)]);

const SUPPORT_POLICY: Shape = Shape::Object(&[
    ("id", Shape::Text),
    ("description", Shape::Text),
    ("url", Shape::Text),
    ("capability", Shape::Text),
    (
        "service",
        Shape::Object(&[
            ("kind", Shape::Text),
            ("min_version", Shape::Text),
            ("before_version", Shape::Text),
        ]),
    ),
    ("hosting", Shape::ListOf(&TEXT)),
    ("os", Shape::ListOf(&TEXT)),
    ("architectures", Shape::ListOf(&TEXT)),
    ("initial", Shape::Text),
    ("changes", Shape::ListOf(&SUPPORT_CHANGE)),
]);

const SUPPORT_CATALOG: Shape = Shape::Object(&[
    (
        "dataset_status",
        Shape::Object(&[
            ("dataset_id", Shape::Text),
            ("scope", Shape::Text),
            ("obtained_at", Shape::Text),
            ("freshness", Shape::Text),
            ("complete", Shape::Boolean),
        ]),
    ),
    ("policies", Shape::ListOf(&SUPPORT_POLICY)),
]);

const INVENTORY: Shape = Shape::Object(&[
    ("runners", Shape::Nullable(&RUNNERS)),
    ("support", Shape::Nullable(&SUPPORT_CATALOG)),
]);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SnapshotDocument {
    #[serde(default)]
    scope: String,
    #[serde(default, rename = "obtained_at")]
    _obtained_at: String,
    #[serde(default)]
    freshness: String,
    #[serde(default)]
    complete: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InventoryDocument {
    #[serde(default)]
    runners: Option<Vec<RunnerDocument>>,
    #[serde(default)]
    support: Option<SupportCatalogDocument>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunnerDocument {
    #[serde(default)]
    hosting: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    group: String,
    #[serde(default)]
    os: String,
    #[serde(default)]
    architecture: String,
    #[serde(default, rename = "default_shell")]
    _default_shell: String,
    #[serde(default)]
    case_sensitivity: String,
    #[serde(default, rename = "sh_is_dash")]
    _sh_is_dash: bool,
    #[serde(default, rename = "ephemeral")]
    _ephemeral: bool,
}

#[derive(Deserialize, Default, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct DatasetStatusDocument {
    #[serde(default)]
    dataset_id: String,
    #[serde(default)]
    scope: String,
    #[serde(default)]
    obtained_at: String,
    #[serde(default)]
    freshness: String,
    #[serde(default)]
    complete: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SupportCatalogDocument {
    #[serde(default)]
    dataset_status: DatasetStatusDocument,
    #[serde(default)]
    policies: Vec<SupportPolicyDocument>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SupportPolicyDocument {
    #[serde(default)]
    id: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    capability: String,
    #[serde(default)]
    service: ServiceScopeDocument,
    #[serde(default)]
    hosting: Vec<String>,
    #[serde(default)]
    os: Vec<String>,
    #[serde(default)]
    architectures: Vec<String>,
    #[serde(default)]
    initial: String,
    #[serde(default)]
    changes: Vec<SupportChangeDocument>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ServiceScopeDocument {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    min_version: String,
    #[serde(default)]
    before_version: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SupportChangeDocument {
    #[serde(default)]
    on: String,
    #[serde(default)]
    state: String,
}

/// Reads a runner snapshot file as the `--runner-snapshot` flag and the snapshot provider of the
/// Go implementation read it. The content is an inventory object, a string that holds one, or
/// `null` for a missing inventory.
///
/// - [`runners.go`, lines 54 to 96][snapshot-file]
/// - [`snapshot.go`, lines 39 to 122][inventory]
/// - [`support_validation.go`, lines 21 to 89][support-catalog]
///
/// [snapshot-file]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/cli/runners.go#L54-L96
/// [inventory]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/snapshot.go#L39-L122
/// [support-catalog]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/model/runners/runnerapi/support_validation.go#L21-L89
pub fn parse_runner_snapshot(
    text: &str,
    requested_scope: &str,
) -> Result<RunnerInventory, RunnerSnapshotProblem> {
    let undecodable = |part: RunnerSnapshotPart| {
        move |problem: JsonShapeProblem| RunnerSnapshotProblem::Undecodable { part, problem }
    };
    let root = parsed(text).map_err(undecodable(RunnerSnapshotPart::Snapshot))?;
    let (content, rest) = content_of(root).map_err(undecodable(RunnerSnapshotPart::Snapshot))?;
    let snapshot: SnapshotDocument = document(rest, SNAPSHOT, RunnerSnapshotPart::Snapshot)?;
    let freshness = inventory_freshness(&snapshot.freshness).ok_or_else(|| {
        RunnerSnapshotProblem::InvalidFreshness {
            freshness: snapshot.freshness.clone(),
        }
    })?;
    if snapshot.scope != requested_scope {
        return Err(RunnerSnapshotProblem::ScopeMismatch {
            snapshot_scope: snapshot.scope,
            requested_scope: requested_scope.to_owned(),
        });
    }
    let inventory_node = match content {
        JsonNode::Null => None,
        JsonNode::Text(text) if text.is_empty() => None,
        JsonNode::Text(text) => {
            Some(parsed(&text).map_err(undecodable(RunnerSnapshotPart::Inventory))?)
        }
        other @ (JsonNode::Boolean(_)
        | JsonNode::Number
        | JsonNode::List(_)
        | JsonNode::Object(_)) => Some(other),
    };
    let Some(inventory_node) = inventory_node else {
        return Ok(RunnerInventory::missing(requested_scope));
    };
    let inventory: InventoryDocument =
        document(inventory_node, INVENTORY, RunnerSnapshotPart::Inventory)?;
    let runners = inventory_runners(inventory.runners)?;
    let support = inventory
        .support
        .map(|catalog| support_catalog(catalog, requested_scope))
        .transpose()?;
    Ok(RunnerInventory {
        scope: snapshot.scope,
        freshness,
        complete: snapshot.complete,
        runners,
        support,
    })
}

/// Go reads `content` as raw JSON and the rest of the snapshot as a struct.
fn content_of(root: JsonNode) -> Result<(JsonNode, JsonNode), JsonShapeProblem> {
    let JsonNode::Object(members) = root else {
        return Ok((JsonNode::Null, root));
    };
    let (content, rest): (Vec<_>, Vec<_>) =
        members.into_iter().partition(|(name, _)| name == "content");
    let mut content = content.into_iter().map(|(_, value)| value);
    let first = content.next().unwrap_or(JsonNode::Null);
    if content.next().is_some() {
        return Err(JsonShapeProblem::RepeatedMember {
            path: "content".to_owned(),
        });
    }
    Ok((first, JsonNode::Object(rest)))
}

fn document<Document: serde::de::DeserializeOwned>(
    node: JsonNode,
    shape: Shape,
    part: RunnerSnapshotPart,
) -> Result<Document, RunnerSnapshotProblem> {
    let undecodable =
        |problem: JsonShapeProblem| RunnerSnapshotProblem::Undecodable { part, problem };
    let value = conformed(node, shape, "").map_err(undecodable)?;
    serde_json::from_value(value)
        .map_err(|error| undecodable(JsonShapeProblem::Syntax(error.to_string())))
}

fn inventory_freshness(text: &str) -> Option<InventoryFreshness> {
    match text {
        "fresh" => Some(InventoryFreshness::Fresh),
        "stale" => Some(InventoryFreshness::Stale),
        "missing" => Some(InventoryFreshness::Missing),
        _ => None,
    }
}

fn inventory_runners(
    runners: Option<Vec<RunnerDocument>>,
) -> Result<Vec<InventoryRunner>, RunnerSnapshotProblem> {
    let runners = runners.ok_or(RunnerSnapshotProblem::MissingRunners)?;
    let mut names = HashSet::new();
    runners
        .into_iter()
        .map(|runner| {
            if runner.name.trim().is_empty() || !names.insert(runner.name.clone()) {
                return Err(RunnerSnapshotProblem::EmptyOrDuplicateRunnerName {
                    name: runner.name,
                });
            }
            let hosting = match runner.hosting.as_str() {
                "" => RunnerHostingKind::Unknown,
                "hosted" => RunnerHostingKind::Hosted,
                "self-hosted" => RunnerHostingKind::SelfHosted,
                _ => {
                    return Err(RunnerSnapshotProblem::InvalidRunnerHosting {
                        runner: runner.name,
                        hosting: runner.hosting,
                    });
                }
            };
            let operating_system = match runner.os.as_str() {
                "" | "unknown" => RunnerOperatingSystemKind::Unknown,
                "linux" => RunnerOperatingSystemKind::Linux,
                "macos" => RunnerOperatingSystemKind::MacOs,
                "windows" => RunnerOperatingSystemKind::Windows,
                _ => {
                    return Err(RunnerSnapshotProblem::InvalidRunnerOperatingSystem {
                        runner: runner.name,
                        operating_system: runner.os,
                    });
                }
            };
            if !matches!(
                runner.case_sensitivity.as_str(),
                "" | "unknown" | "sensitive" | "insensitive"
            ) {
                return Err(RunnerSnapshotProblem::InvalidRunnerCaseSensitivity {
                    runner: runner.name,
                    case_sensitivity: runner.case_sensitivity,
                });
            }
            if runner.labels.iter().any(|label| label.trim().is_empty()) {
                return Err(RunnerSnapshotProblem::EmptyRunnerLabel {
                    runner: runner.name,
                });
            }
            Ok(InventoryRunner {
                name: runner.name,
                hosting,
                labels: runner.labels,
                group: (!runner.group.is_empty()).then_some(runner.group),
                operating_system,
                architecture: (!runner.architecture.is_empty())
                    .then(|| normalized_architecture(&runner.architecture)),
            })
        })
        .collect()
}

fn support_catalog(
    catalog: SupportCatalogDocument,
    requested_scope: &str,
) -> Result<RunnerSupportCatalog, RunnerSnapshotProblem> {
    let status = catalog.dataset_status;
    if catalog.policies.is_empty() && status == DatasetStatusDocument::default() {
        return Ok(RunnerSupportCatalog {
            policies: Vec::new(),
            fresh_and_complete: false,
        });
    }
    if catalog.policies.len() > 256
        || status.dataset_id.is_empty()
        || status.scope != requested_scope
    {
        return Err(RunnerSnapshotProblem::InvalidSupportCatalogIdentity);
    }
    let freshness = inventory_freshness(&status.freshness).ok_or_else(|| {
        RunnerSnapshotProblem::InvalidSupportCatalogFreshness {
            freshness: status.freshness.clone(),
        }
    })?;
    let mut identifiers = HashSet::new();
    let policies = catalog
        .policies
        .into_iter()
        .map(|policy| {
            let id = policy.id.clone();
            support_policy(policy, &mut identifiers).map_err(|defect| {
                RunnerSnapshotProblem::InvalidSupportPolicy { policy: id, defect }
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(RunnerSupportCatalog {
        policies,
        fresh_and_complete: freshness == InventoryFreshness::Fresh && status.complete,
    })
}

fn support_policy(
    policy: SupportPolicyDocument,
    identifiers: &mut HashSet<String>,
) -> Result<RunnerSupportPolicy, RunnerSupportPolicyDefect> {
    use RunnerSupportPolicyDefect as Defect;
    if policy.id.len() > 128
        || policy.capability.len() > 128
        || !is_support_identifier(&policy.id)
        || !identifiers.insert(policy.id.clone())
        || !is_support_identifier(&policy.capability)
        || policy.description.is_empty()
        || policy.description.len() > 4096
    {
        return Err(Defect::InvalidIdentifierOrDescription);
    }
    if policy.url.len() > 2048 || !is_https_url_without_user(&policy.url) {
        return Err(Defect::InvalidUrl);
    }
    let service = service_scope(policy.service)?;
    if policy.hosting.len() > 3
        || policy.os.len() > 4
        || policy.architectures.len() > 64
        || policy.changes.len() > 128
    {
        return Err(Defect::TooManyEntries);
    }
    let hosting = policy
        .hosting
        .iter()
        .map(|hosting| match hosting.as_str() {
            "hosted" => Ok(RunnerHostingKind::Hosted),
            "self-hosted" => Ok(RunnerHostingKind::SelfHosted),
            _ => Err(Defect::InvalidHosting),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let operating_systems = policy
        .os
        .iter()
        .map(|operating_system| match operating_system.as_str() {
            "linux" => Ok(RunnerOperatingSystemKind::Linux),
            "macos" => Ok(RunnerOperatingSystemKind::MacOs),
            "windows" => Ok(RunnerOperatingSystemKind::Windows),
            _ => Err(Defect::InvalidOperatingSystem),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let architectures = policy
        .architectures
        .iter()
        .map(|architecture| {
            let architecture = normalized_architecture(architecture);
            if is_architecture_name(&architecture) {
                Ok(architecture)
            } else {
                Err(Defect::InvalidArchitecture)
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    let initial = support_state(&policy.initial).ok_or(Defect::InvalidInitialState)?;
    let mut changes: Vec<SupportChange> = Vec::new();
    for change in policy.changes {
        let on = CalendarDate::parse(&change.on).ok_or(Defect::InvalidChange)?;
        let state = support_state(&change.state).ok_or(Defect::InvalidChange)?;
        if changes.last().is_some_and(|last| on <= last.on) {
            return Err(Defect::InvalidChange);
        }
        changes.push(SupportChange { on, state });
    }
    Ok(RunnerSupportPolicy {
        id: policy.id,
        description: policy.description,
        url: policy.url,
        capability: match policy.capability.as_str() {
            "job-execution" => RunnerCapability::JobExecution,
            "native-aarch32-userspace" => RunnerCapability::NativeAarch32Userspace,
            _ => RunnerCapability::Unrecognized(policy.capability),
        },
        service,
        hosting,
        operating_systems,
        architectures,
        initial,
        changes,
        announced: None,
    })
}

fn service_scope(service: ServiceScopeDocument) -> Result<ServiceScope, RunnerSupportPolicyDefect> {
    use RunnerSupportPolicyDefect as Defect;
    let kind = match service.kind.as_str() {
        "" => None,
        other => Some(ServiceKind::parse(other).ok_or(Defect::InvalidServiceKind)?),
    };
    let has_bounds = !service.min_version.is_empty() || !service.before_version.is_empty();
    if has_bounds && kind != Some(ServiceKind::GitHubEnterpriseServer) {
        return Err(Defect::VersionBoundsWithoutEnterpriseServer);
    }
    let version = |text: &str| -> Result<Option<ServerVersion>, RunnerSupportPolicyDefect> {
        if text.is_empty() {
            return Ok(None);
        }
        ServerVersion::parse(text)
            .map(Some)
            .ok_or(Defect::InvalidServiceVersion)
    };
    let minimum_version = version(&service.min_version)?;
    let version_before = version(&service.before_version)?;
    if let (Some(minimum), Some(before)) = (&minimum_version, &version_before)
        && minimum.compare(before).is_ge()
    {
        return Err(Defect::EmptyVersionRange);
    }
    Ok(ServiceScope {
        kind,
        minimum_version,
        version_before,
    })
}

fn support_state(text: &str) -> Option<SupportState> {
    match text {
        "" => Some(SupportState::Unknown),
        "supported" => Some(SupportState::Supported),
        "deprecated" => Some(SupportState::Deprecated),
        "unsupported" => Some(SupportState::Unsupported),
        _ => None,
    }
}

fn is_support_identifier(text: &str) -> bool {
    !text.is_empty()
        && text.split(['.', '-']).all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        })
}

fn is_architecture_name(text: &str) -> bool {
    text.bytes().enumerate().all(|(index, byte)| {
        byte.is_ascii_lowercase()
            || byte.is_ascii_digit()
            || (index > 0 && matches!(byte, b'.' | b'_' | b'-'))
    }) && !text.is_empty()
}

fn is_https_url_without_user(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    !authority.is_empty() && !authority.contains('@') && !url.contains(char::is_whitespace)
}
