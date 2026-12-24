use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use actionlint_conformance_testing::upstream_checkouts;
use actionlint_source_text::{ByteOffset, SourceId, SourceText, Span};
use actionlint_workflow_documents::file_dialects::file_dialect;
use actionlint_workflow_documents::lowering::{
    LoweringProblem, lower_action_manifest, lower_workflow,
};
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::template_tree::read_template_tree;
use actionlint_yaml_syntax::parse_yaml;

fn is_yaml_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "yml" || extension == "yaml")
}

fn collect_files(directory: &Path, inside_testdata: bool, files: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(directory)
        .unwrap_or_else(|error| panic!("{}: {error}", directory.display()));
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            let is_testdata = path.file_name().is_some_and(|name| name == "testdata");
            collect_files(&path, inside_testdata || is_testdata, files);
        } else if inside_testdata && is_yaml_file(&path) {
            files.push(path);
        }
    }
}

fn corpus_files() -> Vec<PathBuf> {
    let actionlint = upstream_checkouts::actionlint();
    let mut files = Vec::new();
    collect_files(&actionlint.join(".github"), true, &mut files);
    collect_files(&actionlint, false, &mut files);
    collect_files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows"),
        true,
        &mut files,
    );
    files.sort();
    files.dedup();
    files
}

fn is_action_manifest(path: &Path) -> bool {
    let named_like_manifest = path
        .file_name()
        .is_some_and(|name| name == "action.yml" || name == "action.yaml");
    let in_workflows_directory = path
        .components()
        .collect::<Vec<_>>()
        .windows(2)
        .any(|pair| pair[0].as_os_str() == ".github" && pair[1].as_os_str() == "workflows");
    named_like_manifest && !in_workflows_directory
}

fn span_bounds_in_debug_output(debug: &str) -> Vec<(u32, u32)> {
    let marker = "Span { start: ByteOffset(";
    let mut bounds = Vec::new();
    let mut rest = debug;
    while let Some(index) = rest.find(marker) {
        rest = &rest[index + marker.len()..];
        let start_end = rest.find(')').unwrap();
        let start: u32 = rest[..start_end].parse().unwrap();
        let end_marker = "end: ByteOffset(";
        let end_index = rest.find(end_marker).unwrap() + end_marker.len();
        let end_text = &rest[end_index..];
        let end: u32 = end_text[..end_text.find(')').unwrap()].parse().unwrap();
        bounds.push((start, end));
    }
    bounds
}

fn problem_kind_name(problem: &LoweringProblem) -> String {
    let debug = format!("{:?}", problem.kind);
    debug.split([' ', '{', '(']).next().unwrap().to_owned()
}

#[test]
fn every_corpus_file_lowers_with_spans_inside_the_file() {
    let files = corpus_files();
    assert!(files.len() > 100, "{}", files.len());
    let known_span = Span::new(ByteOffset::new(7), ByteOffset::new(9)).unwrap();
    similar_asserts::assert_eq!(
        actual: span_bounds_in_debug_output(&format!("{known_span:?}")),
        expected: [(7, 9)]
    );
    let mut files_with_a_value_and_no_span = Vec::new();
    let mut lowered_files = 0;
    let mut files_without_problems = 0;
    let mut unreadable_files = 0;
    let mut manifests = 0;
    let mut problem_counts: BTreeMap<String, usize> = BTreeMap::new();
    for (index, path) in files.iter().enumerate() {
        let Ok(text) = std::fs::read_to_string(path) else {
            unreadable_files += 1;
            continue;
        };
        let source = SourceText::new(
            SourceId::new(u32::try_from(index).unwrap()),
            path.to_string_lossy(),
            text,
        )
        .unwrap();
        let file_length = source.text().len();
        let stream = parse_yaml(&source);
        let manifest = is_action_manifest(path);
        manifests += usize::from(manifest);
        let mut problems = Vec::new();
        let mut debug_output = String::new();
        let mut lowered_to_a_value = false;
        let kind = if manifest {
            DocumentKind::ActionManifest
        } else {
            DocumentKind::Workflow
        };
        for document in &stream.documents {
            let template = read_template_tree(
                document,
                file_dialect(kind).template_nesting_depth_limit.value,
            );
            if manifest {
                let lowered = lower_action_manifest(&template);
                lowered_to_a_value |= lowered.value.is_some();
                debug_output.push_str(&format!("{:?}", lowered.value));
                problems.extend(lowered.problems);
            } else {
                let lowered = lower_workflow(&template, &stream.syntax_problems);
                lowered_to_a_value |= lowered.value.is_some();
                debug_output.push_str(&format!("{:?}", lowered.value));
                problems.extend(lowered.problems);
            }
        }
        let span_bounds = span_bounds_in_debug_output(&debug_output);
        if lowered_to_a_value && span_bounds.is_empty() {
            files_with_a_value_and_no_span.push(path.clone());
        }
        for (start, end) in span_bounds {
            assert!(
                start <= end && usize::try_from(end).unwrap() <= file_length,
                "{}: span {start}..{end} outside {file_length}",
                path.display()
            );
        }
        for problem in &problems {
            assert!(
                problem.span.end().to_usize() <= file_length,
                "{}: {problem:?}",
                path.display()
            );
            *problem_counts
                .entry(problem_kind_name(problem))
                .or_default() += 1;
        }
        lowered_files += 1;
        files_without_problems += usize::from(problems.is_empty());
    }
    similar_asserts::assert_eq!(actual: files_with_a_value_and_no_span, expected: Vec::<PathBuf>::new());
    let mut ranked: Vec<_> = problem_counts.into_iter().collect();
    ranked.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    println!(
        "corpus: {} files, {lowered_files} lowered, {manifests} action manifests, {unreadable_files} unreadable, {files_without_problems} without problems",
        files.len()
    );
    for (kind, count) in ranked.iter().take(10) {
        println!("  {count:6} {kind}");
    }
}
