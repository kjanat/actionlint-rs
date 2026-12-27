use actionlint_diagnostics::Fix;
use actionlint_diagnostics::FixApplicability;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::TextEdit;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_model::DocumentOrigin;
use actionlint_project_model::Project;
use actionlint_project_model::UsesSite;
use actionlint_workflow_documents::model::RepositoryReference;
use actionlint_workflow_documents::model::UsesReference;
use actionlint_workflow_documents::model::is_full_commit_object_id;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescribedRewrite {
    pub location: Location,
    pub fix: Fix,
}

fn described_rewrite(
    source: &SourceText,
    site: &UsesSite<'_>,
    title: String,
    edits: Vec<TextEdit>,
) -> Option<DescribedRewrite> {
    Some(DescribedRewrite {
        location: Location {
            source: source.id(),
            span: site.specification.text.span,
        },
        fix: Fix::new(title, FixApplicability::NeedsReview, edits).ok()?,
    })
}

fn edit_at(
    source: &SourceText,
    start: usize,
    length: usize,
    replacement: String,
) -> Option<TextEdit> {
    Some(TextEdit {
        location: Location {
            source: source.id(),
            span: span_at(start, length)?,
        },
        replacement,
    })
}

fn span_at(start: usize, length: usize) -> Option<Span> {
    Span::new(
        ByteOffset::from_usize(start)?,
        ByteOffset::from_usize(start + length)?,
    )
}

fn verbatim_value_span(source: &SourceText, site: &UsesSite<'_>) -> Option<Span> {
    let span = site.specification.verbatim_text_span?;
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
    described_rewrite(
        source,
        site,
        format!("Write \"{replacement}/{path}\""),
        vec![edit_at(
            source,
            span.start().to_usize(),
            1,
            replacement.to_owned(),
        )?],
    )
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
    let commit = project.resolved_commit(site.id)?;
    let span = verbatim_value_span(source, site)?;
    let written = &site.specification.text.value;
    let ref_start = written
        .strip_suffix(git_ref.as_str())?
        .strip_suffix('@')?
        .len()
        + 1;
    let value_end = site.specification.text.span.end().to_usize();
    let rest_of_line = source.text().get(value_end..)?;
    let rest_of_line = rest_of_line.split('\n').next()?;
    if !rest_of_line.trim().is_empty() {
        return None;
    }
    let mut edits = vec![edit_at(
        source,
        span.start().to_usize() + ref_start,
        git_ref.len(),
        commit.to_owned(),
    )?];
    let value_start = site.specification.text.span.start().to_usize();
    let block_scalar = source
        .text()
        .get(value_start..span.start().to_usize())
        .is_some_and(|header| header.contains('\n'));
    if !block_scalar {
        edits.push(edit_at(source, value_end, 0, format!(" # {git_ref}"))?);
    }
    described_rewrite(
        source,
        site,
        format!("Pin \"{git_ref}\" to commit {commit}"),
        edits,
    )
}

pub fn uses_rewrites(project: &Project) -> Vec<DescribedRewrite> {
    let mut rewrites = Vec::new();
    for document in project
        .documents()
        .iter()
        .filter(|document| document.origin() == DocumentOrigin::ProjectFile)
    {
        let source = document.source();
        for site in project
            .uses_sites()
            .into_iter()
            .filter(|site| site.id.document == document.id())
            .filter(|site| site.specification.alias_use_span.is_none())
        {
            rewrites.extend(prefix_rewrite(source, &site));
            rewrites.extend(pin_rewrite(project, source, &site));
        }
    }
    rewrites
}
