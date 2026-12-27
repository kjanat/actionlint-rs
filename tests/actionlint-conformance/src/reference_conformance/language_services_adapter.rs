use indoc::indoc;
use std::path::Path;

use yaml_rust2::Yaml;
use yaml_rust2::YamlLoader;

use super::adapter_errors::AdapterError;
use super::adapter_errors::FixtureStructureProblem;
use super::fixture_files::read_fixture_text;
use super::fixture_files::relative_slash_path;
use super::fixture_files::sorted_files_in_directory;
use super::reference_cases::CaseIdentifier;
use super::reference_cases::ComparisonCriterion;
use super::reference_cases::FixtureLimit;
use super::reference_cases::InputKind;
use super::reference_cases::ReferenceCase;
use super::reference_cases::ReferenceExpectation;

const READER_FIXTURE_DIRECTORY: &str = "workflow-parser/testdata/reader";

const LANGUAGE_SERVICE_TEST_FILES: [(&str, usize); 2] = [
    (
        "languageservice/src/validate.service-container-command.test.ts",
        5,
    ),
    ("languageservice/src/validate.yaml-anchors.test.ts", 8),
];

const FIXTURE_LIMIT_KEYS: [(&str, FixtureLimit); 5] = [
    ("max-depth", FixtureLimit::MaximumObjectDepth),
    ("max-file-size", FixtureLimit::MaximumFileSize),
    ("max-job-limit", FixtureLimit::MaximumJobCount),
    ("max-result-size", FixtureLimit::MaximumResultSize),
    (
        "max-nested-reusable-workflows-depth",
        FixtureLimit::MaximumNestedReusableWorkflowsDepth,
    ),
];

pub(crate) fn language_services_cases(checkout: &Path) -> Result<Vec<ReferenceCase>, AdapterError> {
    let mut cases = Vec::new();
    let reader_files =
        sorted_files_in_directory(&checkout.join(READER_FIXTURE_DIRECTORY), |name| {
            name.ends_with(".yml")
        })?;
    for path in reader_files {
        let fixture = relative_slash_path(checkout, &path);
        cases.push(reader_fixture_case(&fixture, &read_fixture_text(&path)?)?);
    }
    for (file, expected_block_count) in LANGUAGE_SERVICE_TEST_FILES {
        let text = read_fixture_text(&checkout.join(file))?;
        cases.extend(language_service_test_cases(
            file,
            &text,
            expected_block_count,
        )?);
    }
    Ok(cases)
}

fn structure_changed(fixture: &str, problem: FixtureStructureProblem) -> AdapterError {
    AdapterError::FixtureStructureChanged {
        fixture: fixture.to_owned(),
        problem,
    }
}

pub fn split_reader_fixture_documents(text: &str) -> Vec<&str> {
    let mut documents = Vec::new();
    let mut document_start = 0;
    let mut search_start = 0;
    while let Some(found) = text[search_start..].find(indoc! {r#"

        ---"#})
    {
        let newline = search_start + found;
        let after_marker = &text[newline
            + indoc! {r#"

            ---"#}
            .len()..];
        let separator_length = if after_marker.starts_with('\n') {
            Some(
                indoc! {r#"

                ---
            "#}
                .len(),
            )
        } else if after_marker.starts_with("\r\n") {
            Some(concat!("\n", "---\r\n",).len())
        } else {
            None
        };
        match separator_length {
            Some(length) => {
                let carriage_return_before =
                    newline > document_start && text.as_bytes()[newline - 1] == b'\r';
                let separator_start = newline - usize::from(carriage_return_before);
                documents.push(&text[document_start..separator_start]);
                document_start = newline + length;
                search_start = document_start;
            }
            None => search_start = newline + 1,
        }
    }
    documents.push(&text[document_start..]);
    documents
}

fn declared_limits(fixture: &str, metadata: &str) -> Result<Vec<FixtureLimit>, AdapterError> {
    let loaded = YamlLoader::load_from_str(metadata)
        .map_err(|_| structure_changed(fixture, FixtureStructureProblem::UnreadableMetadata))?;
    let Some(document) = loaded.first() else {
        return Ok(Vec::new());
    };
    let Yaml::Hash(entries) = document else {
        return Err(structure_changed(
            fixture,
            FixtureStructureProblem::UnreadableMetadata,
        ));
    };
    Ok(FIXTURE_LIMIT_KEYS
        .iter()
        .filter(|(key, _)| entries.contains_key(&Yaml::String((*key).to_owned())))
        .map(|(_, limit)| *limit)
        .collect())
}

fn expected_error_count(fixture: &str, expectation: &str) -> Result<usize, AdapterError> {
    let malformed = || structure_changed(fixture, FixtureStructureProblem::MalformedExpectedErrors);
    let value: serde_json::Value = serde_json::from_str(expectation).map_err(|_| malformed())?;
    let errors = value.as_object().and_then(|object| {
        object
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case("errors"))
            .map(|(_, errors)| errors)
    });
    match errors {
        None | Some(serde_json::Value::Null) => Ok(0),
        Some(serde_json::Value::Array(errors)) => {
            let every_error_has_a_message = errors.iter().all(|error| {
                error.as_object().is_some_and(|object| {
                    object.iter().any(|(key, message)| {
                        key.eq_ignore_ascii_case("message") && message.is_string()
                    })
                })
            });
            if every_error_has_a_message {
                Ok(errors.len())
            } else {
                Err(malformed())
            }
        }
        Some(_) => Err(malformed()),
    }
}

pub fn reader_fixture_case(fixture: &str, text: &str) -> Result<ReferenceCase, AdapterError> {
    let documents = split_reader_fixture_documents(text);
    let [metadata, workflow, .., expectation] = documents.as_slice() else {
        return Err(structure_changed(
            fixture,
            FixtureStructureProblem::FewerThanThreeDocuments {
                document_count: documents.len(),
            },
        ));
    };
    let limits = declared_limits(fixture, metadata)?;
    let error_count = expected_error_count(fixture, expectation)?;
    let criterion = match (error_count, limits.as_slice()) {
        (1, [limit]) => ComparisonCriterion::RejectionByFixtureLimit { limit: *limit },
        (1, [_, _, ..]) => {
            return Err(structure_changed(
                fixture,
                FixtureStructureProblem::MoreThanOneLimitInMetadata,
            ));
        }
        _ => ComparisonCriterion::Acceptance,
    };
    let reference_expectation = if error_count > 0 {
        ReferenceExpectation::Rejected
    } else {
        ReferenceExpectation::Accepted
    };
    Ok(ReferenceCase {
        identifier: CaseIdentifier::new(fixture),
        input: (*workflow).to_owned(),
        input_kind: InputKind::Workflow,
        reference_expectation,
        criterion,
    })
}

struct TestBlock<'text> {
    name: &'text str,
    body: &'text str,
}

fn test_blocks(text: &str) -> Vec<TestBlock<'_>> {
    const OPENING: &str = "  it(\"";
    const AFTER_NAME: &str = "\", async () => {";
    let mut headers = Vec::new();
    let mut line_start = 0;
    while line_start < text.len() {
        let line_end = text[line_start..]
            .find('\n')
            .map_or(text.len(), |offset| line_start + offset);
        let line = &text[line_start..line_end];
        if let Some(rest) = line.strip_prefix(OPENING)
            && let Some(name_length) = rest.find('"')
            && !rest[..name_length].is_empty()
            && rest[name_length..].starts_with(AFTER_NAME)
        {
            let name_start = line_start + OPENING.len();
            let header_end = name_start + name_length + AFTER_NAME.len();
            headers.push((
                line_start,
                &text[name_start..name_start + name_length],
                header_end,
            ));
        }
        line_start = line_end + 1;
    }
    headers
        .iter()
        .enumerate()
        .map(|(index, (_, name, header_end))| {
            let body_end = headers
                .get(index + 1)
                .map_or(text.len(), |(next_start, _, _)| *next_start);
            TestBlock {
                name,
                body: &text[*header_end..body_end],
            }
        })
        .collect()
}

fn template_literals(body: &str) -> Vec<&str> {
    let mut literals = Vec::new();
    let mut search_start = 0;
    while let Some(opening) = body[search_start..].find('`') {
        let content_start = search_start + opening + 1;
        match body[content_start..].find('`') {
            Some(0) => search_start = content_start,
            Some(length) => {
                literals.push(&body[content_start..content_start + length]);
                search_start = content_start + length + 1;
            }
            None => break,
        }
    }
    literals
}

fn message_filters(body: &str) -> Vec<String> {
    const OPENING: &str = "d.message.includes(\"";
    let mut words = Vec::new();
    let mut search_start = 0;
    while let Some(found) = body[search_start..].find(OPENING) {
        let word_start = search_start + found + OPENING.len();
        let Some(word_length) = body[word_start..].find('"') else {
            break;
        };
        let after_word = &body[word_start + word_length..];
        if word_length > 0 && after_word.starts_with("\")") {
            words.push(body[word_start..word_start + word_length].to_owned());
        }
        search_start = word_start + word_length;
    }
    words
}

pub fn language_service_test_cases(
    file: &str,
    text: &str,
    expected_block_count: usize,
) -> Result<Vec<ReferenceCase>, AdapterError> {
    let blocks = test_blocks(text);
    if blocks.len() != expected_block_count {
        return Err(structure_changed(
            file,
            FixtureStructureProblem::UnexpectedTestBlockCount {
                expected: expected_block_count,
                found: blocks.len(),
            },
        ));
    }
    let mut cases = Vec::new();
    for block in blocks {
        let identifier = format!("{file}/{}", block.name);
        let literals = template_literals(block.body);
        let [workflow] = literals.as_slice() else {
            return Err(structure_changed(
                &identifier,
                FixtureStructureProblem::NotExactlyOneLiteralTemplate,
            ));
        };
        if workflow.contains('\\') || workflow.contains("${") {
            return Err(structure_changed(
                &identifier,
                FixtureStructureProblem::NotExactlyOneLiteralTemplate,
            ));
        }
        let expects_problems = block.body.contains(".toBeGreaterThan(0)");
        let expects_no_problems = block.body.contains(".toEqual([])");
        let expects_completion = block.body.contains("expect(result).toBeDefined()");
        let filters = message_filters(block.body);
        let criterion = if !expects_problems && !expects_no_problems {
            if !expects_completion {
                return Err(structure_changed(
                    &identifier,
                    FixtureStructureProblem::UnrecognizedAssertion,
                ));
            }
            ComparisonCriterion::CompletionWithoutPanic
        } else if filters.is_empty() {
            ComparisonCriterion::Acceptance
        } else {
            ComparisonCriterion::ProblemsWhoseSourceTextContains { words: filters }
        };
        let reference_expectation = if expects_problems {
            ReferenceExpectation::Rejected
        } else {
            ReferenceExpectation::Accepted
        };
        cases.push(ReferenceCase {
            identifier: CaseIdentifier::new(identifier),
            input: (*workflow).to_owned(),
            input_kind: InputKind::Workflow,
            reference_expectation,
            criterion,
        });
    }
    Ok(cases)
}
