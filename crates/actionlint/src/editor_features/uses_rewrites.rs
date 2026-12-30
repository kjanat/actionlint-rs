use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_semantic::DocumentOrigin;
use actionlint_semantic::Project;
use actionlint_semantic::UsesSite;
use actionlint_workflow::model::RepositoryReference;
use actionlint_workflow::model::UsesReference;
use actionlint_workflow::model::is_full_commit_object_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewriteEdit {
    pub span: Span,
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescribedRewrite {
    pub location: Location,
    pub title: String,
    pub edits: Vec<RewriteEdit>,
}

fn span_at(start: usize, length: usize) -> Option<Span> {
    Span::new(
        ByteOffset::from_usize(start)?,
        ByteOffset::from_usize(start + length)?,
    )
}

fn verbatim_value_span(source: &SourceText, site: &UsesSite<'_>) -> Option<Span> {
    let span = site.specification.text.text_span?;
    (source.slice(span)? == site.specification.text.value).then_some(span)
}

fn prefix_rewrite(source: &SourceText, site: &UsesSite<'_>) -> Option<DescribedRewrite> {
    let span = verbatim_value_span(source, site)?;
    let written = &site.specification.text.value;
    let (path, replacement) = match &site.specification.reference {
        UsesReference::Workspace { .. } => (written.strip_prefix("./")?, "$"),
        UsesReference::SelfRepository { .. } => match written.strip_prefix("$/") {
            Some(path) => (path, "."),
            None => (written.strip_prefix("./")?, "$"),
        },
        UsesReference::Repository(_)
        | UsesReference::UnresolvableRepository(_)
        | UsesReference::ContainerImage { .. }
        | UsesReference::Unknown(_) => return None,
    };
    Some(DescribedRewrite {
        location: Location {
            source: source.id(),
            span: site.specification.text.span,
        },
        title: format!("Write \"{replacement}/{path}\""),
        edits: vec![RewriteEdit {
            span: span_at(span.start().to_usize(), 1)?,
            replacement: replacement.to_owned(),
        }],
    })
}

fn pin_rewrite(
    project: &Project,
    source: &SourceText,
    site: &UsesSite<'_>,
) -> Option<DescribedRewrite> {
    let UsesReference::Repository(RepositoryReference {
        git_ref: Some(git_ref),
        ..
    }) = &site.specification.reference
    else {
        return None;
    };
    if is_full_commit_object_id(git_ref) {
        return None;
    }
    let commit = project.commit_for_pin(site.id)?.as_str();
    let ref_span = site.specification.written_ref_span(source)?;
    let value_end = site.specification.text.span.end().to_usize();
    let rest_of_line = source.text().get(value_end..)?;
    let rest_of_line = rest_of_line.split('\n').next()?;
    if !rest_of_line.trim().is_empty() {
        return None;
    }
    let mut edits = vec![RewriteEdit {
        span: ref_span,
        replacement: commit.to_owned(),
    }];
    let value_start = site.specification.text.span.start().to_usize();
    let block_scalar = source
        .text()
        .get(value_start..ref_span.start().to_usize())
        .is_some_and(|header| header.contains('\n'));
    if !block_scalar {
        edits.push(RewriteEdit {
            span: span_at(value_end, 0)?,
            replacement: format!(" # {git_ref}"),
        });
    }
    Some(DescribedRewrite {
        location: Location {
            source: source.id(),
            span: site.specification.text.span,
        },
        title: format!("Pin \"{git_ref}\" to commit {commit}"),
        edits,
    })
}

pub fn rewrites_for_site(
    project: &Project,
    site: &UsesSite<'_>,
) -> impl Iterator<Item = DescribedRewrite> {
    let source = project
        .document(site.id.document)
        .filter(|document| document.origin() == DocumentOrigin::ProjectFile)
        .filter(|_| site.specification.alias_use_span.is_none())
        .filter(|document| !document.shares_text_with_alias(site.specification.text.span))
        .map(|document| document.source());
    source
        .and_then(|source| prefix_rewrite(source, site))
        .into_iter()
        .chain(source.and_then(|source| pin_rewrite(project, source, site)))
}

pub fn uses_rewrites(project: &Project) -> Vec<DescribedRewrite> {
    project
        .uses_sites()
        .iter()
        .flat_map(|site| rewrites_for_site(project, site))
        .collect()
}
