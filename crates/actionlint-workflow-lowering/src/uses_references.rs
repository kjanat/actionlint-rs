use actionlint_source_text::Span;
use actionlint_template_tree::{TemplateNode, TemplateScalar};
use actionlint_workflow_model::{
    ActionHost, HostScheme, RepositoryReference, RepositoryReferenceDefect, Spanned,
    UnknownUsesReason, UnresolvableRepositoryReference, UsesReference, UsesSpecification,
};

use crate::lowerer::{Emptiness, Lowerer};
use crate::problems::{ExpressionUsage, LoweringProblemKind};

const WORKSPACE_PREFIX: &str = "./";
const BACKSLASH_WORKSPACE_PREFIX: &str = ".\\";
const SELF_REPOSITORY_PREFIX: &str = "$/";
const CONTAINER_PREFIX: &str = "docker://";
const BUILTIN_PREFIX: &str = "builtin:";
const SELF_HOST_PREFIX: &str = "self:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UsesOwner {
    Step,
    Job,
}

pub fn lower_step_uses(text: &str) -> UsesReference {
    classify(text, UsesOwner::Step)
}

pub fn lower_job_uses(text: &str) -> UsesReference {
    match text.strip_prefix(WORKSPACE_PREFIX) {
        Some(path) => classify(&format!("{SELF_REPOSITORY_PREFIX}{path}"), UsesOwner::Job),
        None => classify(text, UsesOwner::Job),
    }
}

/// The runner accepts `docker://`, `./` and `.\` step references without a check.
///
/// - [`WorkflowTemplateConverter.cs`, lines 1761 to 1782][step-uses-check]
///
/// [step-uses-check]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L1761-L1782
fn classify(raw: &str, owner: UsesOwner) -> UsesReference {
    if raw.is_empty() {
        return UsesReference::Unknown(UnknownUsesReason::Empty);
    }
    if raw.contains("${{") {
        return UsesReference::Unknown(UnknownUsesReason::ContainsExpression);
    }
    if let Some(path) = raw.strip_prefix(WORKSPACE_PREFIX) {
        return UsesReference::Workspace {
            path: path.to_owned(),
        };
    }
    if let (UsesOwner::Step, Some(path)) = (owner, raw.strip_prefix(BACKSLASH_WORKSPACE_PREFIX)) {
        return UsesReference::Workspace {
            path: path.to_owned(),
        };
    }
    if let Some(path) = raw.strip_prefix(SELF_REPOSITORY_PREFIX) {
        if raw.contains('@') {
            return UsesReference::Unknown(UnknownUsesReason::SelfRepositoryPathWithRef);
        }
        return UsesReference::SelfRepository {
            path: path.trim_start_matches('/').to_owned(),
        };
    }
    if let Some(image) = raw.strip_prefix(CONTAINER_PREFIX) {
        return UsesReference::ContainerImage {
            image: image.to_owned(),
        };
    }
    if let Some(name) = raw.strip_prefix(BUILTIN_PREFIX) {
        if name.is_empty() {
            return UsesReference::Unknown(UnknownUsesReason::EmptyBuiltinName);
        }
        return UsesReference::Builtin {
            name: name.to_owned(),
        };
    }
    classify_repository(raw).unwrap_or_else(UsesReference::Unknown)
}

fn classify_repository(raw: &str) -> Result<UsesReference, UnknownUsesReason> {
    let (host, location) = match raw.strip_prefix(SELF_HOST_PREFIX) {
        Some(rest) => (ActionHost::SelfHost, rest),
        None => (ActionHost::DefaultHost, raw),
    };
    let (host, path, git_ref) = match location.split_once("://") {
        Some(_) if host == ActionHost::SelfHost => return Err(UnknownUsesReason::UnusableHostUrl),
        Some((scheme, rest)) => {
            let (rest, git_ref) = match rest.rsplit_once('@') {
                Some((_, "")) => return Err(UnknownUsesReason::MissingRef),
                Some((rest, git_ref)) => (rest, Some(git_ref.to_owned())),
                None => (rest, None),
            };
            let (scheme, authority, path) = parse_host_url(scheme, rest)?;
            (
                ActionHost::ExplicitHost {
                    scheme,
                    authority: authority.to_owned(),
                },
                path.to_owned(),
                git_ref,
            )
        }
        None => {
            let (path, git_ref) = parse_repository_action(location)?;
            (host, path, Some(git_ref.to_owned()))
        }
    };
    let defect = repository_path_defect(&path)?.or_else(|| {
        git_ref
            .as_deref()
            .and_then(|git_ref| git_ref.chars().find(|character| character.is_whitespace()))
            .map(|character| RepositoryReferenceDefect::WhitespaceInGitRef { character })
    });
    if let Some(defect) = defect {
        return Ok(UsesReference::UnresolvableRepository(
            UnresolvableRepositoryReference {
                host,
                path,
                git_ref,
                defect,
            },
        ));
    }
    let (owner, repository, subpath) = split_repository_path(&path)?;
    Ok(UsesReference::Repository(RepositoryReference {
        host,
        owner,
        repository,
        subpath,
        git_ref,
    }))
}

/// The runner splits `owner/repo[/path]@ref` this way.
///
/// - [`PipelineTemplateConverter.cs`, lines 629 to 641][repository-action-split]
///
/// [repository-action-split]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTPipelines/Pipelines/ObjectTemplating/PipelineTemplateConverter.cs#L629-L641
fn parse_repository_action(spec: &str) -> Result<(String, &str), UnknownUsesReason> {
    let Some((location, git_ref)) = spec.split_once('@') else {
        return Err(UnknownUsesReason::MissingRef);
    };
    if git_ref.contains('@') {
        return Err(UnknownUsesReason::RepeatedAtSign);
    }
    if !location.contains(['/', '\\']) {
        return Err(UnknownUsesReason::MissingOwner);
    }
    let segments: Vec<&str> = location
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty())
        .collect();
    if segments.len() < 2 || git_ref.is_empty() {
        return Err(UnknownUsesReason::EmptyOwnerRepositoryOrRef);
    }
    Ok((segments.join("/"), git_ref))
}

fn repository_path_defect(
    location: &str,
) -> Result<Option<RepositoryReferenceDefect>, UnknownUsesReason> {
    let parts: Vec<&str> = location.split('/').collect();
    if parts.len() < 2 || parts.contains(&"") {
        return Err(UnknownUsesReason::PathDoesNotIdentifyRepository);
    }
    if let Some(character) = location
        .chars()
        .find(|character| matches!(character, '@' | ':' | '\\') || character.is_whitespace())
    {
        return Ok(Some(
            RepositoryReferenceDefect::CharacterNotAllowedInRepositoryPath { character },
        ));
    }
    if parts.iter().any(|part| matches!(*part, "." | "..")) {
        return Ok(Some(RepositoryReferenceDefect::DotSegmentInRepositoryPath));
    }
    Ok(None)
}

fn split_repository_path(
    location: &str,
) -> Result<(String, String, Option<String>), UnknownUsesReason> {
    match location.split('/').collect::<Vec<_>>().as_slice() {
        [owner, repository] => Ok(((*owner).to_owned(), (*repository).to_owned(), None)),
        [owner, repository, subpath @ ..] => Ok((
            (*owner).to_owned(),
            (*repository).to_owned(),
            Some(subpath.join("/")),
        )),
        _ => Err(UnknownUsesReason::PathDoesNotIdentifyRepository),
    }
}

fn parse_host_url<'url>(
    scheme: &str,
    rest: &'url str,
) -> Result<(HostScheme, &'url str, &'url str), UnknownUsesReason> {
    let unusable = UnknownUsesReason::UnusableHostUrl;
    let scheme = match scheme.to_ascii_lowercase().as_str() {
        "https" => HostScheme::Https,
        "http" => HostScheme::Http,
        _ => return Err(unusable),
    };
    if rest.contains(['?', '#']) {
        return Err(unusable);
    }
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let port_is_valid = authority
        .rsplit_once(':')
        .is_none_or(|(_, port)| port.chars().all(|character| character.is_ascii_digit()));
    if authority.is_empty() || authority.contains('@') || !port_is_valid {
        return Err(unusable);
    }
    Ok((scheme, authority, path))
}

impl Lowerer {
    pub(crate) fn uses_specification(
        &mut self,
        node: &TemplateNode<'_>,
        owner: UsesOwner,
    ) -> Option<UsesSpecification> {
        if let Some(TemplateScalar::SingleExpression(_) | TemplateScalar::Interpolated(_)) =
            node.as_scalar()
        {
            self.report(
                node.problem_span(),
                LoweringProblemKind::ExpressionNotAllowed {
                    usage: ExpressionUsage::Value,
                },
            );
            let occurrence = self.next_uses_occurrence();
            return node.yaml.as_scalar().map(|scalar| UsesSpecification {
                occurrence,
                text: Spanned {
                    value: scalar.value.clone(),
                    span: node.span,
                },
                alias_use_span: alias_use_span(node),
                verbatim_text_span: scalar.source_map.verbatim_source_span(),
                reference: UsesReference::Unknown(UnknownUsesReason::ContainsExpression),
            });
        }
        let text = self.text(node, Emptiness::Allowed)?;
        let reference = match owner {
            UsesOwner::Step => lower_step_uses(&text),
            UsesOwner::Job => lower_job_uses(&text),
        };
        if let UsesReference::Unknown(reason) = reference {
            self.report(
                node.problem_span(),
                LoweringProblemKind::InvalidUsesReference { reason },
            );
        }
        let verbatim_text_span = node
            .yaml
            .as_scalar()
            .filter(|scalar| scalar.value == text)
            .and_then(|scalar| scalar.source_map.verbatim_source_span());
        Some(UsesSpecification {
            occurrence: self.next_uses_occurrence(),
            text: Spanned {
                value: text,
                span: node.span,
            },
            alias_use_span: alias_use_span(node),
            verbatim_text_span,
            reference,
        })
    }
}

fn alias_use_span(node: &TemplateNode<'_>) -> Option<Span> {
    node.reached_through_alias
        .map(|alias_use| alias_use.alias.span)
}
