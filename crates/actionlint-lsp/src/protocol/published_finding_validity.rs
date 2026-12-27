use std::cell::OnceCell;
use std::path::Path;

use actionlint::configuration::CONFIGURATION_FILE_CANDIDATES;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::parse_yaml;
use lsp_types::Range;

use crate::protocol::position_conversion::byte_span_of;
use crate::protocol::position_conversion::lsp_range;
use crate::protocol::published_diagnostics::PublishedAnalysis;
use crate::protocol::published_diagnostics::PublishedDiagnostic;
use crate::protocol::published_diagnostics::PublishedValidity;
use crate::protocol::published_diagnostics::TrackedTextEdit;
use actionlint::editor_features::finding_syntax_context::ParsedYamlText;
use actionlint::editor_features::text_change_mapping::span_after_change;
use actionlint::editor_features::text_change_mapping::text_change_between;

fn source_text(text: &str) -> Option<SourceText> {
    SourceText::new(SourceId::new(0), "", text).ok()
}

struct TextHistory<'texts> {
    texts: &'texts [String],
}

struct LocationInLatestText {
    span: Span,
    range: Range,
}

impl TextHistory<'_> {
    fn location_in_latest_text(
        &self,
        range: Range,
        expected_text: &str,
    ) -> Option<LocationInLatestText> {
        let (first, later) = self.texts.split_first()?;
        let span = byte_span_of(&source_text(first)?, range)?;
        let mut bytes = span.start().to_usize()..span.end().to_usize();
        let mut previous = first;
        for text in later {
            bytes = span_after_change(bytes, &text_change_between(previous, text))?;
            previous = text;
        }
        (previous.get(bytes.clone())? == expected_text).then_some(())?;
        let span = Span::new(
            ByteOffset::from_usize(bytes.start)?,
            ByteOffset::from_usize(bytes.end)?,
        )?;
        Some(LocationInLatestText {
            span,
            range: lsp_range(&source_text(previous)?, span)?,
        })
    }
}

fn withhold(diagnostic: &mut PublishedDiagnostic) {
    diagnostic.validity = PublishedValidity::WithheldUntilTheRecheck;
    for fix in &mut diagnostic.fixes {
        fix.validity = PublishedValidity::WithheldUntilTheRecheck;
    }
}

fn configuration_governs(
    changed: &Path,
    finding_path: &Path,
    configuration_file: Option<&Path>,
) -> bool {
    configuration_file == Some(changed)
        || CONFIGURATION_FILE_CANDIDATES.iter().any(|(candidate, _)| {
            changed.ends_with(candidate)
                && changed
                    .ancestors()
                    .nth(Path::new(candidate).components().count())
                    .is_some_and(|root| finding_path.starts_with(root))
        })
}

fn follow_edits(history: &TextHistory<'_>, edits: &mut [TrackedTextEdit]) -> bool {
    edits.iter_mut().all(|tracked| {
        match history.location_in_latest_text(tracked.edit.range, &tracked.replaced_text) {
            Some(location) => {
                tracked.edit.range = location.range;
                true
            }
            None => false,
        }
    })
}

impl PublishedAnalysis {
    pub fn withhold_findings_that_read(
        &mut self,
        changed: &Path,
        configuration_file: Option<&Path>,
    ) {
        for file in &mut self.files {
            for diagnostic in &mut file.diagnostics {
                let reads_the_changed_file = file.path != changed
                    && (diagnostic
                        .depends_on
                        .iter()
                        .any(|dependency| changed.starts_with(dependency))
                        || configuration_governs(changed, &file.path, configuration_file));
                if reads_the_changed_file {
                    withhold(diagnostic);
                }
                for fix in &mut diagnostic.fixes {
                    if fix
                        .edits
                        .iter()
                        .any(|edits| edits.path == changed && edits.path != file.path)
                    {
                        fix.validity = PublishedValidity::WithheldUntilTheRecheck;
                    }
                }
            }
        }
        for rewrite in &mut self.rewrites {
            let reads_the_changed_file = rewrite.path != changed
                && (rewrite
                    .depends_on
                    .iter()
                    .any(|dependency| changed.starts_with(dependency))
                    || configuration_governs(changed, &rewrite.path, configuration_file));
            if reads_the_changed_file {
                rewrite.validity = PublishedValidity::WithheldUntilTheRecheck;
            }
        }
        for target in &mut self.hover_targets {
            let reads_the_changed_file = target.path != changed
                && (target
                    .depends_on
                    .iter()
                    .any(|dependency| changed.starts_with(dependency))
                    || configuration_governs(changed, &target.path, configuration_file));
            if reads_the_changed_file {
                target.validity = PublishedValidity::WithheldUntilTheRecheck;
            }
        }
    }

    pub fn follow_text_changes(&mut self, path: &Path, texts: &[String]) {
        let history = TextHistory { texts };
        let latest_source = texts.last().and_then(|text| source_text(text));
        let latest_yaml_stream = OnceCell::new();
        let latest_yaml = || {
            latest_source.as_ref().map(|source| {
                ParsedYamlText::new(
                    source,
                    latest_yaml_stream.get_or_init(|| parse_yaml(source)),
                )
            })
        };
        for file in self.files.iter_mut().filter(|file| file.path == path) {
            for diagnostic in &mut file.diagnostics {
                if diagnostic.validity == PublishedValidity::WithheldUntilTheRecheck {
                    continue;
                }
                let Some(location) = history
                    .location_in_latest_text(diagnostic.diagnostic.range, &diagnostic.origin_text)
                    .filter(|location| {
                        diagnostic
                            .syntax_context
                            .holds_in(latest_yaml(), location.span)
                    })
                else {
                    withhold(diagnostic);
                    continue;
                };
                diagnostic.diagnostic.range = location.range;
                for fix in &mut diagnostic.fixes {
                    let followed = fix
                        .edits
                        .iter_mut()
                        .filter(|edits| edits.path == path)
                        .all(|edits| follow_edits(&history, &mut edits.edits));
                    if !followed {
                        fix.validity = PublishedValidity::WithheldUntilTheRecheck;
                    }
                }
            }
        }
        for link in self
            .navigation_links
            .iter_mut()
            .filter(|link| link.places().any(|placed| placed.path == path))
            .filter(|link| link.validity == PublishedValidity::MatchesTheCurrentText)
        {
            let followed = [&mut link.reference, &mut link.declaration]
                .into_iter()
                .chain(link.bindings.iter_mut())
                .filter(|placed| placed.path == path)
                .all(
                    |placed| match history.location_in_latest_text(placed.range, &placed.text) {
                        Some(location) => {
                            placed.range = location.range;
                            true
                        }
                        None => false,
                    },
                );
            if !followed {
                link.validity = PublishedValidity::WithheldUntilTheRecheck;
            }
        }
        for rewrite in self
            .rewrites
            .iter_mut()
            .filter(|rewrite| rewrite.path == path)
            .filter(|rewrite| rewrite.validity == PublishedValidity::MatchesTheCurrentText)
        {
            let location = history
                .location_in_latest_text(rewrite.range, &rewrite.origin_text)
                .filter(|location| {
                    rewrite
                        .syntax_context
                        .holds_in(latest_yaml(), location.span)
                });
            let edits_followed = rewrite
                .rewrite
                .edits
                .iter_mut()
                .all(|edits| follow_edits(&history, &mut edits.edits));
            match location {
                Some(location) if edits_followed => rewrite.range = location.range,
                Some(_) | None => rewrite.validity = PublishedValidity::WithheldUntilTheRecheck,
            }
        }
        for target in self
            .hover_targets
            .iter_mut()
            .filter(|target| target.path == path)
            .filter(|target| target.validity == PublishedValidity::MatchesTheCurrentText)
        {
            let location = history
                .location_in_latest_text(target.range, &target.origin_text)
                .filter(|location| target.syntax_context.holds_in(latest_yaml(), location.span));
            let content_reads: Option<Vec<Range>> = target
                .content_reads
                .iter()
                .map(|read| {
                    history
                        .location_in_latest_text(read.range, &read.text)
                        .map(|location| location.range)
                })
                .collect();
            match (location, content_reads) {
                (Some(location), Some(content_reads)) => {
                    target.range = location.range;
                    for (read, range) in target.content_reads.iter_mut().zip(content_reads) {
                        read.range = range;
                    }
                }
                (None, _) | (_, None) => {
                    target.validity = PublishedValidity::WithheldUntilTheRecheck;
                }
            }
        }
    }

    pub fn verify_against_opened_text(&mut self, path: &Path, text: &str) {
        self.follow_text_changes(path, &[text.to_owned()]);
    }

    pub fn withhold_findings_in(&mut self, path: &Path) {
        for file in self.files.iter_mut().filter(|file| file.path == path) {
            file.diagnostics.iter_mut().for_each(withhold);
        }
        for target in self
            .hover_targets
            .iter_mut()
            .filter(|target| target.path == path)
        {
            target.validity = PublishedValidity::WithheldUntilTheRecheck;
        }
        for rewrite in self
            .rewrites
            .iter_mut()
            .filter(|rewrite| rewrite.path == path)
        {
            rewrite.validity = PublishedValidity::WithheldUntilTheRecheck;
        }
        for link in self
            .navigation_links
            .iter_mut()
            .filter(|link| link.places().any(|placed| placed.path == path))
        {
            link.validity = PublishedValidity::WithheldUntilTheRecheck;
        }
    }
}

#[cfg(test)]
mod tests {
    use indoc::indoc;
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::str::FromStr;
    use std::sync::Arc;

    use lsp_types::CodeActionKind;
    use lsp_types::Position;
    use lsp_types::TextEdit;
    use lsp_types::Uri;

    use super::*;
    use crate::protocol::published_diagnostics::FileEdits;
    use crate::protocol::published_diagnostics::FixPreference;
    use crate::protocol::published_diagnostics::PublishedFile;
    use crate::protocol::published_diagnostics::PublishedFix;
    use actionlint::editor_features::finding_syntax_context::FindingSyntaxContext;

    const TEXT: &str = indoc! {r#"
        on: push
        key: bad
        other: thing
    "#};

    fn range(line: u32, start: u32, end: u32) -> Range {
        Range {
            start: Position {
                line,
                character: start,
            },
            end: Position {
                line,
                character: end,
            },
        }
    }

    fn tracked(path: &str, range: Range, replaced_text: &str) -> FileEdits {
        FileEdits {
            path: PathBuf::from(path),
            uri: Uri::from_str(&format!("file://{path}")).unwrap(),
            edits: vec![TrackedTextEdit {
                edit: TextEdit {
                    range,
                    new_text: "good".to_owned(),
                },
                replaced_text: replaced_text.to_owned(),
            }],
        }
    }

    fn fix(edits: Vec<FileEdits>) -> PublishedFix {
        PublishedFix {
            title: "Fix".to_owned(),
            kind: CodeActionKind::QUICKFIX,
            preferred: FixPreference::PreferredSafeFix,
            edits,
            validity: PublishedValidity::MatchesTheCurrentText,
        }
    }

    fn syntax_context_of_the_finding() -> FindingSyntaxContext {
        let source = source_text(TEXT).unwrap();
        let start = TEXT.find("bad").unwrap();
        let span = Span::new(
            ByteOffset::from_usize(start).unwrap(),
            ByteOffset::from_usize(start + 3).unwrap(),
        )
        .unwrap();
        ParsedYamlText::new(&source, &parse_yaml(&source)).context_of(span)
    }

    fn analysis(depends_on: &[&str]) -> PublishedAnalysis {
        analysis_with_context(depends_on, syntax_context_of_the_finding())
    }

    fn analysis_with_context(
        depends_on: &[&str],
        syntax_context: FindingSyntaxContext,
    ) -> PublishedAnalysis {
        PublishedAnalysis {
            files: vec![PublishedFile {
                path: PathBuf::from("/repository/a.yml"),
                uri: Uri::from_str("file:///repository/a.yml").unwrap(),
                diagnostics: vec![PublishedDiagnostic {
                    rule: "rule".to_owned(),
                    code: "code".to_owned(),
                    statement: "bad".to_owned(),
                    help: None,
                    reported_text: None,
                    github_verdict: crate::protocol::published_diagnostics::FindingGithubVerdict {
                        evaluation_point: None,
                        blocking: actionlint_diagnostics::Blocking::BlocksTheCheck,
                    },
                    diagnostic: lsp_types::Diagnostic {
                        range: range(1, 5, 8),
                        message: "bad".to_owned(),
                        ..lsp_types::Diagnostic::default()
                    },
                    fixes: vec![
                        fix(vec![tracked("/repository/a.yml", range(1, 5, 8), "bad")]),
                        fix(vec![tracked("/repository/a.yml", range(2, 7, 12), "thing")]),
                        fix(vec![
                            tracked("/repository/a.yml", range(1, 5, 8), "bad"),
                            tracked("/repository/b.yml", range(0, 0, 2), "on"),
                        ]),
                    ],
                    origin_text: "bad".to_owned(),
                    syntax_context: Arc::new(syntax_context),
                    depends_on: depends_on
                        .iter()
                        .map(PathBuf::from)
                        .collect::<BTreeSet<_>>(),
                    validity: PublishedValidity::MatchesTheCurrentText,
                }],
            }],
            hover_targets: Vec::new(),
            rewrites: Vec::new(),
            navigation_links: Vec::new(),
            unplaced: Vec::new(),
            notes: Vec::new(),
        }
    }

    fn diagnostic(analysis: &PublishedAnalysis) -> &PublishedDiagnostic {
        &analysis.files[0].diagnostics[0]
    }

    fn validities(analysis: &PublishedAnalysis) -> Vec<PublishedValidity> {
        let diagnostic = diagnostic(analysis);
        std::iter::once(diagnostic.validity)
            .chain(diagnostic.fixes.iter().map(|fix| fix.validity))
            .collect()
    }

    const VALID: PublishedValidity = PublishedValidity::MatchesTheCurrentText;
    const WITHHELD: PublishedValidity = PublishedValidity::WithheldUntilTheRecheck;

    fn texts(changed: &[&str]) -> Vec<String> {
        std::iter::once(TEXT)
            .chain(changed.iter().copied())
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn a_comment_below_the_finding_keeps_its_ranges_and_a_line_above_moves_them() {
        let path = Path::new("/repository/a.yml");
        let mut published = analysis(&[]);
        published.follow_text_changes(
            path,
            &texts(&[indoc! {r#"
                on: push
                key: bad
                # note
                other: thing
            "#}]),
        );
        similar_asserts::assert_eq!(actual: validities(&published), expected: [VALID, VALID, VALID, VALID]);
        similar_asserts::assert_eq!(actual: diagnostic(&published).diagnostic.range, expected: range(1, 5, 8));
        similar_asserts::assert_eq!(
            actual: diagnostic(&published).fixes[1].edits[0].edits[0].edit.range,
            expected: range(3, 7, 12)
        );
        published.follow_text_changes(
            path,
            &[
                indoc! {r#"
                    on: push
                    key: bad
                    # note
                    other: thing
                "#}
                .to_owned(),
                indoc! {r#"
                    # top
                    on: push
                    key: bad
                    # note
                    other: thing
                "#}
                .to_owned(),
                indoc! {r#"
                    # top

                    on: push
                    key: bad
                    # note
                    other: thing
                "#}
                .to_owned(),
            ],
        );
        similar_asserts::assert_eq!(actual: validities(&published), expected: [VALID, VALID, VALID, VALID]);
        similar_asserts::assert_eq!(actual: diagnostic(&published).diagnostic.range, expected: range(3, 5, 8));
        similar_asserts::assert_eq!(
            actual: diagnostic(&published).fixes[2].edits[0].edits[0].edit.range,
            expected: range(3, 5, 8)
        );
    }

    #[test]
    fn an_edit_of_the_text_a_fix_reads_withholds_the_fix_or_the_whole_finding() {
        let path = Path::new("/repository/a.yml");
        let mut published = analysis(&[]);
        published.follow_text_changes(
            path,
            &texts(&[indoc! {r#"
            on: push
            key: bad
            other: thong
        "#}]),
        );
        similar_asserts::assert_eq!(actual: validities(&published), expected: [VALID, VALID, WITHHELD, VALID]);
        published.follow_text_changes(
            path,
            &texts(&[indoc! {r#"
            on: push
            key: bed
            other: thong
        "#}]),
        );
        similar_asserts::assert_eq!(actual: validities(&published), expected: [WITHHELD; 4]);
        published.follow_text_changes(path, &texts(&[TEXT]));
        similar_asserts::assert_eq!(actual: validities(&published), expected: [WITHHELD; 4]);
    }

    #[test]
    fn an_edit_of_the_key_above_the_finding_withholds_it_unless_its_origin_is_outside_yaml_documents()
     {
        let path = Path::new("/repository/a.yml");
        let renamed = texts(&[indoc! {r#"
            on: push
            kez: bad
            other: thing
        "#}]);
        let mut published = analysis(&[]);
        published.follow_text_changes(path, &renamed);
        similar_asserts::assert_eq!(actual: validities(&published), expected: [WITHHELD; 4]);
        let mut published = analysis(&[]);
        published.follow_text_changes(
            path,
            &texts(&[indoc! {r#"
            on: push
            key: bad # note
            other: thing
        "#}]),
        );
        similar_asserts::assert_eq!(actual: validities(&published), expected: [VALID; 4]);
        let mut published = analysis(&[]);
        published.follow_text_changes(
            path,
            &texts(&[indoc! {r#"
            on:
              key: bad
            other: thing
        "#}]),
        );
        similar_asserts::assert_eq!(actual: validities(&published), expected: [WITHHELD; 4]);
        let mut published = analysis_with_context(
            &[],
            FindingSyntaxContext::OriginIsNotAWorkflowOrActionManifest,
        );
        published.follow_text_changes(path, &renamed);
        similar_asserts::assert_eq!(actual: validities(&published), expected: [VALID; 4]);
    }

    #[test]
    fn an_edit_of_the_scalar_around_the_finding_withholds_it() {
        let mut published = analysis(&[]);
        published.follow_text_changes(
            Path::new("/repository/a.yml"),
            &texts(&[indoc! {r#"
                on: push
                key: very bad
                other: thing
            "#}]),
        );
        similar_asserts::assert_eq!(actual: validities(&published), expected: [WITHHELD; 4]);
    }

    #[test]
    fn an_opened_text_that_differs_under_the_finding_withholds_it() {
        let path = Path::new("/repository/a.yml");
        let mut published = analysis(&[]);
        published.verify_against_opened_text(path, TEXT);
        similar_asserts::assert_eq!(actual: validities(&published), expected: [VALID; 4]);
        published.verify_against_opened_text(
            path,
            indoc! {r#"
            on: push
            key: bed
        "#},
        );
        similar_asserts::assert_eq!(actual: validities(&published), expected: [WITHHELD; 4]);
        let mut published = analysis(&[]);
        published.withhold_findings_in(Path::new("/repository/b.yml"));
        similar_asserts::assert_eq!(actual: validities(&published), expected: [VALID; 4]);
        published.withhold_findings_in(path);
        similar_asserts::assert_eq!(actual: validities(&published), expected: [WITHHELD; 4]);
    }

    #[test]
    fn a_change_to_a_dependency_the_configuration_or_another_edited_file_withholds_the_findings_that_read_it()
     {
        let after_change = |changed: &str, configuration_file: Option<&str>| {
            let mut published = analysis(&["/repository/actions/setup", "/repository/caller.yml"]);
            published
                .withhold_findings_that_read(Path::new(changed), configuration_file.map(Path::new));
            validities(&published)
        };
        similar_asserts::assert_eq!(actual: after_change("/repository/unrelated.yml", None), expected: [VALID; 4]);
        similar_asserts::assert_eq!(actual: after_change("/repository/a.yml", None), expected: [VALID; 4]);
        similar_asserts::assert_eq!(
            actual: after_change("/repository/b.yml", None),
            expected: [VALID, VALID, VALID, WITHHELD]
        );
        similar_asserts::assert_eq!(
            actual: after_change("/repository/actions/setup/action.yml", None),
            expected: [WITHHELD; 4]
        );
        similar_asserts::assert_eq!(actual: after_change("/repository/caller.yml", None), expected: [WITHHELD; 4]);
        similar_asserts::assert_eq!(
            actual: after_change("/repository/.github/actionlint.toml", None),
            expected: [WITHHELD; 4]
        );
        similar_asserts::assert_eq!(
            actual: after_change("/elsewhere/.github/actionlint.yaml", None),
            expected: [VALID; 4]
        );
        similar_asserts::assert_eq!(
            actual: after_change("/settings/lint.yaml", Some("/settings/lint.yaml")),
            expected: [WITHHELD; 4]
        );
    }
}
