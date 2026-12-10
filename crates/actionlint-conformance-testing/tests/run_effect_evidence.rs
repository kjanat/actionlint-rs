use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use actionlint::builtin_rules::GITHUB_PROBE_MEASUREMENTS;
use actionlint_conformance_testing::upstream_checkouts;
use actionlint_rule_api::{
    GithubProbeOutcome, GithubRunEffect, PinnedSourceLine, RuleDeclaration, RunEffectEvidence,
};

const REPOSITORY_INSTRUCTIONS: &str = include_str!("../../../AGENTS.md");

const BOOTSTRAP_CONFIGURATION: &str = include_str!("../../../mise.toml");

struct PinnedCheckout {
    name: String,
    repository: String,
    commit: String,
}

fn quoted_value(line: &str) -> Option<&str> {
    let (_, rest) = line.split_once('"')?;
    rest.split_once('"').map(|(value, _)| value)
}

fn pinned_checkouts() -> Vec<PinnedCheckout> {
    let mut checkouts = Vec::new();
    let mut name: Option<String> = None;
    let mut repository: Option<String> = None;
    for line in BOOTSTRAP_CONFIGURATION.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("\"upstream/") {
            name = rest
                .split_once('"')
                .map(|(checkout, _)| checkout.to_owned());
            repository = None;
        } else if let Some(url) = line.strip_prefix("url").and_then(quoted_value) {
            repository = url
                .strip_prefix("https://github.com/")
                .map(|path| path.trim_end_matches(".git").to_owned());
        } else if let Some(commit) = line.strip_prefix("ref").and_then(quoted_value)
            && let (Some(checkout), Some(pinned_repository)) = (name.take(), repository.take())
        {
            checkouts.push(PinnedCheckout {
                name: checkout,
                repository: pinned_repository,
                commit: commit.to_owned(),
            });
        }
    }
    checkouts
}

fn is_only_punctuation(line: &str) -> bool {
    line.chars().all(|character| "{}[]();,".contains(character))
}

fn defects_of_pinned_lines(
    permalink: &str,
    repository: &str,
    commit: &str,
    file: &str,
    lines: Option<(usize, usize)>,
) -> Vec<String> {
    let checkouts = pinned_checkouts();
    let Some(checkout) = checkouts
        .iter()
        .find(|checkout| checkout.repository == repository)
    else {
        return vec![format!(
            "{permalink}: {repository} is no checkout of mise.toml"
        )];
    };
    if checkout.commit != commit {
        return Vec::new();
    }
    let path = upstream_checkouts::upstream_directory()
        .join(&checkout.name)
        .join(file);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return vec![format!(
            "{permalink}: upstream/{} has no file {file}",
            checkout.name
        )];
    };
    let Some((first, last)) = lines else {
        return Vec::new();
    };
    let cited: Vec<&str> = text
        .lines()
        .skip(first.saturating_sub(1))
        .take(last.saturating_sub(first) + 1)
        .collect();
    if first == 0 || cited.len() != last + 1 - first {
        return vec![format!("{permalink}: {file} has no line {last}")];
    }
    match cited.first().map(|line| line.trim()) {
        Some(line) if is_only_punctuation(line) => {
            vec![format!(
                "{permalink}: the cited line is blank or holds only \"{line}\""
            )]
        }
        _ => Vec::new(),
    }
}

fn cited_source_line(evidence: RunEffectEvidence) -> Option<PinnedSourceLine> {
    match evidence {
        RunEffectEvidence::ActionsRunnerSource(source)
        | RunEffectEvidence::Schema(source)
        | RunEffectEvidence::GoImplementation(source) => Some(source),
        RunEffectEvidence::MeasuredOnGithub { .. } | RunEffectEvidence::DeclaredByPlugin => None,
    }
}

fn defects_of_the_checkout_of_a_cited_line(source: PinnedSourceLine) -> Vec<String> {
    if pinned_checkouts()
        .iter()
        .any(|checkout| checkout.repository == source.repository)
    {
        Vec::new()
    } else {
        vec![format!(
            "{}: {} is no checkout of mise.toml",
            source.permalink(),
            source.repository
        )]
    }
}

fn defects_of_a_cited_line_at_its_pin(source: PinnedSourceLine) -> Vec<String> {
    let PinnedSourceLine {
        repository,
        commit,
        file,
        line,
    } = source;
    let checkouts = pinned_checkouts();
    let Some(checkout) = checkouts
        .iter()
        .find(|checkout| checkout.repository == repository)
    else {
        return Vec::new();
    };
    let checkout_directory = upstream_checkouts::upstream_directory().join(&checkout.name);
    let Some(cited_blob) = blob_id_of_file_at_commit(&checkout_directory, commit, file) else {
        return vec![format!(
            "{file}#L{line}: upstream/{} has no {file} at the cited commit {}",
            checkout.name,
            abbreviated_commit(commit)
        )];
    };
    if blob_id_of_file_at_commit(&checkout_directory, &checkout.commit, file).as_ref()
        != Some(&cited_blob)
    {
        return vec![format!(
            "{file}#L{line}: {repository} changed this file between the cited commit {} and the \
             pin {}, so read the line at the pin and cite the pin",
            abbreviated_commit(commit),
            abbreviated_commit(&checkout.commit)
        )];
    }
    let line = usize::try_from(line).unwrap_or_default();
    defects_of_pinned_lines(
        &source.permalink(),
        repository,
        &checkout.commit,
        file,
        Some((line, line)),
    )
}

fn abbreviated_commit(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

/// Every checkout under `upstream/` is a clone with full history and without blobs
/// (`filter = "blob:none"` in `mise.toml`), so Git names a blob at any commit without a download.
fn blob_id_of_file_at_commit(
    checkout_directory: &Path,
    commit: &str,
    file: &str,
) -> Option<String> {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(checkout_directory)
        .arg("rev-parse")
        .arg("--verify")
        .arg("--quiet")
        .arg(format!("{commit}:{file}"))
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

const SYMBOLIC_LINK_PROBES_STORED_AS_THEIR_TARGET: [(&str, &str); 1] =
    [("probe-symbolic-link.yml", "target-of-the-symbolic-link.yml")];

fn probe_file_names() -> BTreeSet<String> {
    let probes = Path::new(env!("CARGO_MANIFEST_DIR")).join("probes/github");
    let mut names: BTreeSet<String> = std::fs::read_dir(&probes)
        .unwrap()
        .flat_map(|directory| std::fs::read_dir(directory.unwrap().path()).unwrap())
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    for (link, target) in SYMBOLIC_LINK_PROBES_STORED_AS_THEIR_TARGET {
        if names.contains(target) {
            names.insert(link.to_owned());
        }
    }
    names
}

fn is_commit_id(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn outcome_matches_effect(effect: GithubRunEffect, outcome: GithubProbeOutcome) -> bool {
    match (effect, outcome) {
        (
            GithubRunEffect::RunFailsAtLoadOrStartup(_),
            GithubProbeOutcome::WorkflowFileRejectedAtLoad
            | GithubProbeOutcome::RunFailedAtStartup
            | GithubProbeOutcome::RunFailedBeforeAnyJobRan,
        )
        | (
            GithubRunEffect::StepOrJobFailsWhenReached(_),
            GithubProbeOutcome::JobFailedBeforeItsSteps | GithubProbeOutcome::StepFailed,
        )
        | (
            GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing(_),
            GithubProbeOutcome::WorkflowRan,
        ) => true,
        (
            GithubRunEffect::RunFailsAtLoadOrStartup(_),
            GithubProbeOutcome::JobFailedBeforeItsSteps
            | GithubProbeOutcome::StepFailed
            | GithubProbeOutcome::RunCancelledWhileItsJobWaitedForARunner
            | GithubProbeOutcome::WorkflowRan,
        )
        | (
            GithubRunEffect::StepOrJobFailsWhenReached(_),
            GithubProbeOutcome::WorkflowFileRejectedAtLoad
            | GithubProbeOutcome::RunFailedAtStartup
            | GithubProbeOutcome::RunFailedBeforeAnyJobRan
            | GithubProbeOutcome::RunCancelledWhileItsJobWaitedForARunner
            | GithubProbeOutcome::WorkflowRan,
        )
        | (
            GithubRunEffect::RunSucceedsWhileTheStepOrJobDoesNothing(_),
            GithubProbeOutcome::WorkflowFileRejectedAtLoad
            | GithubProbeOutcome::RunFailedAtStartup
            | GithubProbeOutcome::RunFailedBeforeAnyJobRan
            | GithubProbeOutcome::JobFailedBeforeItsSteps
            | GithubProbeOutcome::StepFailed
            | GithubProbeOutcome::RunCancelledWhileItsJobWaitedForARunner,
        )
        | (GithubRunEffect::NoEffectOnTheRun, _) => false,
    }
}

fn defects_of_measurements(effect: GithubRunEffect) -> Vec<String> {
    let Some(RunEffectEvidence::MeasuredOnGithub { measurements }) = effect.evidence() else {
        return Vec::new();
    };
    if measurements.is_empty() {
        return vec!["the evidence lists no measurement".to_owned()];
    }
    let probe_files = probe_file_names();
    let mut defects = Vec::new();
    for measurement in measurements {
        let cited = format!(
            "{} (run {})",
            measurement.file_permalink(),
            measurement.run_link()
        );
        if !is_commit_id(measurement.push.commit) {
            defects.push(format!("{cited}: the commit is no commit id"));
        }
        let file_name = measurement
            .workflow_file
            .strip_prefix(".github/workflows/")
            .unwrap_or(measurement.workflow_file);
        if !probe_files.contains(file_name) {
            defects.push(format!("{cited}: no probe directory holds {file_name}"));
        }
        if !outcome_matches_effect(effect, measurement.outcome) {
            defects.push(format!(
                "{cited}: {} contradicts the declared effect",
                measurement.outcome.description()
            ));
        }
    }
    defects
}

fn defects_of_builtin_effect(effect: GithubRunEffect) -> Vec<String> {
    let Some(evidence) = effect.evidence() else {
        return Vec::new();
    };
    let mut defects: Vec<String> = cited_source_line(evidence)
        .map(defects_of_the_checkout_of_a_cited_line)
        .unwrap_or_default();
    defects.extend(defects_of_measurements(effect));
    if evidence == RunEffectEvidence::DeclaredByPlugin {
        defects.push("a builtin code names its plugin as evidence".to_owned());
    }
    defects
}

fn declared_effects(
    declaration: &RuleDeclaration,
) -> impl Iterator<Item = (String, GithubRunEffect)> + '_ {
    let codes = declaration
        .codes()
        .iter()
        .map(|declared| (declared.code.to_string(), declared.effect_on_github_run));
    let code_families = declaration
        .code_families()
        .iter()
        .map(|family| (family.pattern(), family.effect_on_github_run));
    codes.chain(code_families)
}

#[test]
fn every_builtin_code_that_fails_the_run_cites_evidence_that_exists() {
    let rules = actionlint::builtin_rule_set().unwrap();
    let defects: Vec<String> = rules
        .declarations()
        .iter()
        .flat_map(|declaration| {
            declared_effects(declaration).flat_map(move |(code, effect)| {
                defects_of_builtin_effect(effect)
                    .into_iter()
                    .map(move |defect| format!("{}/{code}: {defect}", declaration.id()))
            })
        })
        .collect();
    similar_asserts::assert_eq!(actual: defects, expected: Vec::<String>::new());
}

#[test]
#[ignore = "mise run test:compatibility checks each cited source line against its upstream/ pin"]
fn every_source_line_cited_by_a_builtin_code_exists_in_a_file_unchanged_at_the_pin() {
    let rules = actionlint::builtin_rule_set().unwrap();
    let defects: Vec<String> = rules
        .declarations()
        .iter()
        .flat_map(|declaration| {
            declared_effects(declaration).flat_map(move |(code, effect)| {
                effect
                    .evidence()
                    .and_then(cited_source_line)
                    .map(defects_of_a_cited_line_at_its_pin)
                    .unwrap_or_default()
                    .into_iter()
                    .map(move |defect| format!("{}/{code}: {defect}", declaration.id()))
            })
        })
        .collect();
    similar_asserts::assert_eq!(actual: defects, expected: Vec::<String>::new());
}

fn rust_source_files_below(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_source_files_below(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

fn comment_text(line: &str) -> Option<&str> {
    let line = line.trim_start();
    line.strip_prefix("///")
        .or_else(|| line.strip_prefix("//"))
        .map(str::trim)
}

fn comment_blocks(text: &str) -> Vec<(usize, Vec<&str>)> {
    let mut blocks: Vec<(usize, Vec<&str>)> = Vec::new();
    let mut previous_was_comment = false;
    for (index, line) in text.lines().enumerate() {
        match comment_text(line) {
            Some(comment) if previous_was_comment => {
                if let Some((_, block)) = blocks.last_mut() {
                    block.push(comment);
                }
            }
            Some(comment) => blocks.push((index + 1, vec![comment])),
            None => {}
        }
        previous_was_comment = comment_text(line).is_some();
    }
    blocks
}

fn link_definition(line: &str) -> Option<(&str, &str)> {
    let (name, url) = line.strip_prefix('[')?.split_once("]: ")?;
    Some((name, url.trim()))
}

fn list_items(block: &[&str]) -> Vec<String> {
    let mut items: Vec<String> = Vec::new();
    let mut in_item = false;
    for line in block {
        if let Some(item) = line.strip_prefix("- ") {
            items.push(item.to_owned());
            in_item = true;
        } else if line.is_empty() || link_definition(line).is_some() {
            in_item = false;
        } else if in_item && let Some(item) = items.last_mut() {
            item.push(' ');
            item.push_str(line);
        }
    }
    items
}

fn defects_of_measurement_block(name: &str, line_number: usize, block: &[&str]) -> Vec<String> {
    let definitions: Vec<(&str, &str)> = block
        .iter()
        .filter_map(|line| link_definition(line))
        .collect();
    let url_of = |reference: &str| {
        definitions
            .iter()
            .find(|(defined, _)| *defined == reference)
            .map(|(_, url)| *url)
    };
    let items = list_items(block);
    let mut defects = Vec::new();
    for line in block {
        if link_definition(line).is_none()
            && (line.contains("/actions/runs/") || line.contains("/.github/workflows/probe-"))
        {
            defects.push(format!(
                "{name}:{line_number}: a probe link stands outside a reference definition"
            ));
        }
    }
    for (reference, file) in &definitions {
        if !file.contains("/.github/workflows/probe-") {
            continue;
        }
        let probe = format!("[probe file][{reference}]");
        let Some(item) = items.iter().find(|item| item.contains(&probe)) else {
            defects.push(format!(
                "{name}:{line_number}: no list item cites {probe} of {file}"
            ));
            continue;
        };
        let run = item
            .split_once("[run][")
            .and_then(|(_, rest)| rest.split_once(']'))
            .and_then(|(run_reference, _)| url_of(run_reference))
            .unwrap_or_default();
        let measurement = GITHUB_PROBE_MEASUREMENTS.iter().find(|measurement| {
            measurement.file_permalink() == *file && measurement.run_link() == run
        });
        match measurement {
            None => defects.push(format!(
                "{name}:{line_number}: no GithubProbeMeasurement holds {file} and the run {run}"
            )),
            Some(measurement) => {
                let outcome = format!(": {}", measurement.outcome.description());
                if !item.contains(&outcome) {
                    defects.push(format!(
                        "{name}:{line_number}: the item for {file} omits \"{}\"",
                        measurement.outcome.description()
                    ));
                }
                if let Some(message) = measurement.github_message
                    && !item.contains(&format!("GitHub said \"{message}\""))
                {
                    defects.push(format!(
                        "{name}:{line_number}: GitHub said \"{message}\", and the item omits it"
                    ));
                }
            }
        }
    }
    defects
}

fn defects_of_citing_comments(path: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap();
    let name = path.display().to_string();
    comment_blocks(&text)
        .iter()
        .flat_map(|(line_number, block)| defects_of_measurement_block(&name, *line_number, block))
        .collect()
}

#[test]
fn every_probe_link_in_a_comment_names_a_measurement_of_the_builtin_rules() {
    let mut files = Vec::new();
    rust_source_files_below(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join(".."),
        &mut files,
    );
    files.sort();
    let defects: Vec<String> = files
        .iter()
        .flat_map(|path| defects_of_citing_comments(path))
        .collect();
    similar_asserts::assert_eq!(actual: defects, expected: Vec::<String>::new());
}

struct SourceLink<'text> {
    text: &'text str,
    repository: String,
    commit: &'text str,
    file: &'text str,
    lines: Option<(usize, usize)>,
}

fn source_link(text: &str) -> Option<SourceLink<'_>> {
    let rest = text.strip_prefix("https://github.com/")?;
    let mut parts = rest.splitn(5, '/');
    let owner = parts.next()?;
    let name = parts.next()?;
    if parts.next()? != "blob" {
        return None;
    }
    let commit = parts.next()?;
    let location = parts.next()?;
    let (file, anchor) = location.split_once("#L").unwrap_or((location, ""));
    let lines = match anchor.split_once("-L") {
        _ if anchor.is_empty() => None,
        Some((first, last)) => Some((first.parse().ok()?, last.parse().ok()?)),
        None => anchor.parse().ok().map(|line| (line, line)),
    };
    Some(SourceLink {
        text,
        repository: format!("{owner}/{name}"),
        commit,
        file,
        lines,
    })
}

fn links_in(text: &str) -> Vec<&str> {
    text.match_indices("https://github.com/")
        .map(|(start, _)| {
            let rest = &text[start..];
            let end = rest
                .find(|character: char| character.is_whitespace() || "<>()\"'`".contains(character))
                .unwrap_or(rest.len());
            rest[..end].trim_end_matches(['.', ',', ';', ':'])
        })
        .collect()
}

/// The header of a generated file names the file its generator reads. That file moves with the
/// pinned checkout.
const GENERATED_FILE_HEADER: &str = "@generated";

fn citation_without_link(text: &str, checkouts: &[PinnedCheckout]) -> Option<String> {
    let mut prose = text.to_owned();
    for link in links_in(text) {
        prose = prose.replace(link, "");
    }
    let words: Vec<&str> = prose
        .split_whitespace()
        .map(|word| word.trim_matches(|character: char| ",.;()`'\"<>".contains(character)))
        .collect();
    for (index, word) in words.iter().enumerate() {
        let names_a_checkout = checkouts
            .iter()
            .any(|checkout| *word == format!("upstream/{}", checkout.name));
        if names_a_checkout
            && words
                .get(index + 1)
                .is_some_and(|path| path.contains(':') || path.contains('.'))
        {
            return Some(format!("{word} {}", words[index + 1]));
        }
        let bare_line = [".cs:", ".ts:", ".go:", ".json:", ".md:"]
            .iter()
            .any(|extension| {
                word.split_once(extension).is_some_and(|(_, line)| {
                    line.chars()
                        .next()
                        .is_some_and(|character| character.is_ascii_digit())
                })
            });
        if bare_line {
            return Some((*word).to_owned());
        }
    }
    None
}

fn defects_of_source_citations(name: &str, lines: &[(usize, &str)]) -> Vec<String> {
    let checkouts = pinned_checkouts();
    let mut defects = Vec::new();
    for (line_number, text) in lines {
        for link in links_in(text).into_iter().filter_map(source_link) {
            if !checkouts
                .iter()
                .any(|checkout| checkout.repository == link.repository)
            {
                continue;
            }
            defects.extend(
                defects_of_pinned_lines(
                    link.text,
                    &link.repository,
                    link.commit,
                    link.file,
                    link.lines,
                )
                .into_iter()
                .map(|defect| format!("{name}:{line_number}: {defect}")),
            );
        }
    }
    let mut start = 0;
    while start < lines.len() {
        let mut end = start + 1;
        while end < lines.len() && lines[end].0 == lines[end - 1].0 + 1 {
            end += 1;
        }
        let block: Vec<&str> = lines[start..end].iter().map(|(_, text)| *text).collect();
        if let Some(citation) = citation_without_link(&block.join(" "), &checkouts) {
            defects.push(format!(
                "{name}:{}: \"{citation}\" cites a source line without a permalink",
                lines[start].0
            ));
        }
        start = end;
    }
    defects
}

#[test]
#[ignore = "mise run test:compatibility checks each permalink against its upstream/ pin"]
fn every_source_citation_in_a_comment_or_in_agents_md_is_a_permalink_to_an_existing_line() {
    let mut files = Vec::new();
    rust_source_files_below(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join(".."),
        &mut files,
    );
    files.sort();
    let mut defects: Vec<String> = files
        .iter()
        .flat_map(|path| {
            let text = std::fs::read_to_string(path).unwrap();
            let comments: Vec<(usize, &str)> = text
                .lines()
                .enumerate()
                .filter_map(|(index, line)| comment_text(line).map(|comment| (index + 1, comment)))
                .filter(|(_, comment)| !comment.starts_with(GENERATED_FILE_HEADER))
                .collect();
            defects_of_source_citations(&path.display().to_string(), &comments)
        })
        .collect();
    let instructions: Vec<(usize, &str)> = REPOSITORY_INSTRUCTIONS
        .lines()
        .enumerate()
        .map(|(index, line)| (index + 1, line))
        .collect();
    defects.extend(defects_of_source_citations("AGENTS.md", &instructions));
    similar_asserts::assert_eq!(actual: defects, expected: Vec::<String>::new());
}
