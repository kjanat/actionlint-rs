use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::go_tokens::{GoToken, GoTokenKind, go_tokens};

const VISITOR_REPORT_TYPE: &str = "report";
const BUNDLED_TOOL_PROVIDERS_DIRECTORY: &str = "internal/model/bundledproviders";
const TOOL_PROVIDER_MANIFEST_FILE: &str = "manifest.json";
const SCANNED_DIRECTORIES: [&str; 2] = ["internal", "cmd"];
const SKIPPED_DIRECTORIES: [&str; 2] = ["internal/development", "testdata"];

/// Types of the Go string constants that name diagnostic codes, and whether the Go output carries
/// the constant's value.
///
/// - `ProblemCode`: [`problem_codes.go`][problem-codes]
/// - `Code` of the workflow parser: [`codes.go`][parser-codes]. The workflow path converts a
///   parser error with `SyntaxCheckFindings`, which leaves the code out:
///   [`syntax-check-findings.go`, line 26][syntax-check-findings]
/// - `EventKind`: [`policy.go`, line 22][event-kind]
/// - `SupportState`: [`support.go`, line 23][support-state]
///
/// [problem-codes]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/actionmeta/problem_codes.go
/// [parser-codes]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/workflows/parser/codes.go
/// [syntax-check-findings]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/syntax-check-findings.go#L26
/// [event-kind]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/lifecycle/policy.go#L22
/// [support-state]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/runners/runnerapi/support.go#L23
const CODE_CONSTANT_TYPES: [(&str, &str, CodeVisibility); 4] = [
    ("actionmeta", "ProblemCode", CodeVisibility::Emitted),
    ("parser", "Code", CodeVisibility::DroppedFromOutput),
    ("lifecycle", "EventKind", CodeVisibility::Emitted),
    ("runnerapi", "SupportState", CodeVisibility::Emitted),
];

/// Code fields and code assignments whose value this scan reads at its origin, keyed by the Go file
/// and the value as written. The origin is a call argument, the `findingKind` table, a code
/// constant, a copy of a finding read before, or the output of an external tool.
const CODE_VALUES_READ_AT_THEIR_ORIGIN: [(&str, &str); 29] = [
    ("internal/checking/expressions/semantics.go", "err.Code"),
    ("internal/checking/expressions/visitor.go", "r.code"),
    (
        "internal/checking/rules/suspicious/expression-findings.go",
        "name",
    ),
    (
        "internal/checking/rules/security/script-injection-inputs.go",
        "code",
    ),
    ("internal/checking/rules/reporting/findings.go", "code"),
    ("internal/model/commands/invocation.go", "code"),
    (
        "internal/languages/expressions/typecheck/errors.go",
        "kind.code",
    ),
    (
        "internal/languages/expressions/typecheck/checker.go",
        "kind.code",
    ),
    (
        "internal/checking/rules/correctness/syntax-check-findings.go",
        "string(issue.Code)",
    ),
    (
        "internal/checking/rules/correctness/shell_validation.go",
        "issue.Code",
    ),
    (
        "internal/checking/rules/correctness/runtime-lifecycle.go",
        "string(evidence.Kind)",
    ),
    (
        "internal/checking/rules/correctness/runner-support.go",
        "string(problem.State)",
    ),
    (
        "internal/checking/rules/correctness/runner-support.go",
        "string(problem.Evidence.Kind)",
    ),
    (
        "internal/checking/rules/correctness/actioncheck/check.go",
        "item.Code",
    ),
    (
        "internal/checking/rules/correctness/actioncheck/check.go",
        "diagnosticCode",
    ),
    (
        "internal/checking/rules/correctness/actioncheck/expression-semantics.go",
        "code",
    ),
    (
        "internal/checking/rules/correctness/action.go",
        "diagnosticCode",
    ),
    ("internal/model/actionmeta/schema.go", "code"),
    ("internal/model/workflows/parser/parse.go", "code"),
    (
        "internal/checking/scriptanalysis/backends/backend.go",
        "d.Code",
    ),
    ("internal/externallinters/process/document.go", "entry.Code"),
    ("internal/externallinters/process/decoder_sarif.go", "code"),
    ("internal/externallinters/process/backend.go", "d.Code"),
    ("internal/model/scriptengine/wire.go", "d.Code"),
    ("internal/model/scriptengine/wire.go", "wire.Code"),
    (
        "internal/results/introducedfindings/introducedfindings.go",
        "finding.Code",
    ),
    ("internal/results/edits/plan.go", "finding.Code"),
    ("internal/results/report/summary.go", "key.code"),
    ("internal/output/rendered_finding.go", "d.Code"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CodeVisibility {
    Emitted,
    DroppedFromOutput,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct GoSourceLocation {
    pub file: String,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct UnrecognizedCodeValue {
    pub location: GoSourceLocation,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct GoRuleAndCode {
    pub rule: String,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GoSourceDiagnostics {
    pub rule_names: BTreeSet<String>,
    pub emitted_codes: BTreeMap<String, BTreeSet<GoSourceLocation>>,
    pub codes_dropped_from_output: BTreeMap<String, BTreeSet<GoSourceLocation>>,
    pub rule_and_code_pairs: BTreeSet<GoRuleAndCode>,
    pub unrecognized_code_values: Vec<UnrecognizedCodeValue>,
    pub read_at_origin_entries_without_a_site: Vec<String>,
    pub string_literals_by_file: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoSourceScanError {
    UnreadablePath {
        path: PathBuf,
        error_kind: ErrorKind,
    },
}

struct GoFile {
    relative_path: String,
    package: String,
    tokens: Vec<GoToken>,
}

fn collect_go_files(
    checkout: &Path,
    directory: &Path,
    files: &mut Vec<GoFile>,
) -> Result<(), GoSourceScanError> {
    let unreadable = |path: &Path, error: std::io::Error| GoSourceScanError::UnreadablePath {
        path: path.to_path_buf(),
        error_kind: error.kind(),
    };
    let mut entries: Vec<PathBuf> = std::fs::read_dir(directory)
        .map_err(|error| unreadable(directory, error))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<_, _>>()
        .map_err(|error| unreadable(directory, error))?;
    entries.sort();
    for path in entries {
        let relative_path = path
            .strip_prefix(checkout)
            .map(|relative| relative.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if path.is_dir() {
            let skipped = SKIPPED_DIRECTORIES.iter().any(|skipped| {
                relative_path == *skipped || relative_path.ends_with(&format!("/{skipped}"))
            });
            if !skipped {
                collect_go_files(checkout, &path, files)?;
            }
            continue;
        }
        if !relative_path.ends_with(".go") || relative_path.ends_with("_test.go") {
            continue;
        }
        let text = std::fs::read_to_string(&path).map_err(|error| unreadable(&path, error))?;
        let tokens = go_tokens(&text);
        let package = tokens
            .iter()
            .position(|token| token.is_identifier("package"))
            .and_then(|index| tokens.get(index + 1))
            .map(|token| token.text.clone())
            .unwrap_or_default();
        files.push(GoFile {
            relative_path,
            package,
            tokens,
        });
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct StringConstant {
    type_name: Option<String>,
    value: String,
    location: GoSourceLocation,
}

fn string_constant_at(file: &GoFile, position: usize) -> Option<(String, StringConstant)> {
    let tokens = &file.tokens;
    let name = tokens.get(position)?;
    let mut cursor = position + 1;
    let mut type_name = None;
    if let Some(declared_type) = tokens
        .get(cursor)
        .filter(|token| token.kind == GoTokenKind::Identifier)
    {
        type_name = Some(declared_type.text.clone());
        cursor += 1;
    }
    let assigned = tokens.get(cursor)?.is_punctuation("=");
    let value = tokens.get(cursor + 1)?;
    let concatenated = tokens
        .get(cursor + 2)
        .is_some_and(|token| token.is_punctuation("+"));
    (assigned && value.kind == GoTokenKind::StringLiteral && !concatenated).then(|| {
        (
            name.text.clone(),
            StringConstant {
                type_name,
                value: value.text.clone(),
                location: GoSourceLocation {
                    file: file.relative_path.clone(),
                    line: name.line,
                },
            },
        )
    })
}

fn string_constants(file: &GoFile) -> BTreeMap<String, StringConstant> {
    let mut constants = BTreeMap::new();
    let tokens = &file.tokens;
    for index in 0..tokens.len() {
        if !tokens[index].is_identifier("const") {
            continue;
        }
        let grouped = tokens
            .get(index + 1)
            .is_some_and(|token| token.is_punctuation("("));
        if !grouped {
            constants.extend(string_constant_at(file, index + 1));
            continue;
        }
        let mut depth = 0_i32;
        let mut position = index + 2;
        while let Some(token) = tokens.get(position) {
            if token.is_punctuation("(") {
                depth += 1;
            } else if token.is_punctuation(")") {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            } else if depth == 0
                && token.kind == GoTokenKind::Identifier
                && tokens[position - 1].line != token.line
            {
                constants.extend(string_constant_at(file, position));
            }
            position += 1;
        }
    }
    constants
}

fn expression_end(tokens: &[GoToken], start: usize, ends_at_line_end: bool) -> usize {
    let line = tokens.get(start).map_or(0, |token| token.line);
    let mut depth = 0_i32;
    let mut index = start;
    while let Some(token) = tokens.get(index) {
        if ends_at_line_end && token.line != line {
            break;
        }
        if token.kind == GoTokenKind::Punctuation {
            match token.text.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" if depth == 0 => break,
                ")" | "]" | "}" => depth -= 1,
                "," if depth == 0 => break,
                _ => {}
            }
        }
        index += 1;
    }
    index
}

fn enclosing_literal_type(tokens: &[GoToken], index: usize) -> Option<&str> {
    let mut depth = 0_i32;
    for position in (0..index).rev() {
        let token = &tokens[position];
        if token.is_punctuation("}") {
            depth += 1;
        } else if token.is_punctuation("{") {
            if depth == 0 {
                return position
                    .checked_sub(1)
                    .and_then(|before| tokens.get(before))
                    .filter(|before| before.kind == GoTokenKind::Identifier)
                    .map(|before| before.text.as_str());
            }
            depth -= 1;
        }
    }
    None
}

fn concatenated_string_literals(tokens: &[GoToken]) -> Vec<String> {
    let mut literals = Vec::new();
    let mut index = 0;
    while let Some(token) = tokens.get(index) {
        index += 1;
        if token.kind != GoTokenKind::StringLiteral {
            continue;
        }
        let mut literal = token.text.clone();
        while let [plus, next, ..] = &tokens[index..]
            && plus.is_punctuation("+")
            && next.kind == GoTokenKind::StringLiteral
        {
            literal.push_str(&next.text);
            index += 2;
        }
        literals.push(literal);
    }
    literals
}

fn joined(tokens: &[GoToken]) -> String {
    tokens
        .iter()
        .map(|token| match token.kind {
            GoTokenKind::StringLiteral => format!("{:?}", token.text),
            GoTokenKind::Identifier | GoTokenKind::Punctuation | GoTokenKind::Other => {
                token.text.clone()
            }
        })
        .collect()
}

fn call_arguments(tokens: &[GoToken], open_parenthesis: usize) -> Vec<&[GoToken]> {
    let mut arguments = Vec::new();
    let mut start = open_parenthesis + 1;
    loop {
        let end = expression_end(tokens, start, false);
        if end > start {
            arguments.push(&tokens[start..end]);
        }
        if tokens
            .get(end)
            .is_none_or(|token| !token.is_punctuation(","))
        {
            break;
        }
        start = end + 1;
    }
    arguments
}

struct ScanContext<'scan> {
    constants_by_package: BTreeMap<String, BTreeMap<String, StringConstant>>,
    used_read_at_origin_entries: BTreeSet<(&'static str, &'static str)>,
    code_constant_names: BTreeMap<(String, String), CodeVisibility>,
    diagnostics: &'scan mut GoSourceDiagnostics,
}

impl ScanContext<'_> {
    fn record_code(&mut self, file: &GoFile, line: usize, value: &str) {
        if value.is_empty() {
            return;
        }
        self.diagnostics
            .emitted_codes
            .entry(value.to_owned())
            .or_default()
            .insert(GoSourceLocation {
                file: file.relative_path.clone(),
                line,
            });
    }

    fn package_constant(&self, package: &str, name: &str) -> Option<&StringConstant> {
        self.constants_by_package.get(package)?.get(name)
    }

    fn is_code_constant(&self, file: &GoFile, value: &[GoToken]) -> bool {
        let inner = match value {
            [conversion, open, inner @ .., close]
                if conversion.is_identifier("string")
                    && open.is_punctuation("(")
                    && close.is_punctuation(")") =>
            {
                inner
            }
            other => other,
        };
        let (package, name) = match inner {
            [name] if name.kind == GoTokenKind::Identifier => (file.package.as_str(), &name.text),
            [package, dot, name]
                if package.kind == GoTokenKind::Identifier
                    && dot.is_punctuation(".")
                    && name.kind == GoTokenKind::Identifier =>
            {
                (package.text.as_str(), &name.text)
            }
            _ => return false,
        };
        self.package_constant(package, name)
            .is_some_and(|constant| {
                constant.type_name.as_ref().is_some_and(|type_name| {
                    self.code_constant_names
                        .contains_key(&(package.to_owned(), type_name.clone()))
                })
            })
    }

    fn classify_code_value(&mut self, file: &GoFile, line: usize, value: &[GoToken]) {
        if let [literal] = value
            && literal.kind == GoTokenKind::StringLiteral
        {
            self.record_code(file, line, &literal.text);
            return;
        }
        if let [name] = value
            && name.kind == GoTokenKind::Identifier
            && let Some(constant) = self.package_constant(&file.package, &name.text)
            && constant.type_name.is_none()
        {
            let constant_value = constant.value.clone();
            self.record_code(file, line, &constant_value);
            return;
        }
        if self.is_code_constant(file, value) {
            return;
        }
        let text = joined(value);
        let read_at_origin = CODE_VALUES_READ_AT_THEIR_ORIGIN
            .iter()
            .find(|(path, expression)| *path == file.relative_path && *expression == text);
        if let Some(entry) = read_at_origin {
            self.used_read_at_origin_entries.insert(*entry);
        } else {
            self.diagnostics
                .unrecognized_code_values
                .push(UnrecognizedCodeValue {
                    location: GoSourceLocation {
                        file: file.relative_path.clone(),
                        line,
                    },
                    value: text,
                });
        }
    }

    fn literal_or_constant(&self, file: &GoFile, value: &[GoToken]) -> Option<String> {
        match value {
            [literal] if literal.kind == GoTokenKind::StringLiteral => Some(literal.text.clone()),
            [name] if name.kind == GoTokenKind::Identifier => self
                .package_constant(&file.package, &name.text)
                .map(|constant| constant.value.clone()),
            _ => None,
        }
    }

    fn scan_code_positions(&mut self, file: &GoFile) {
        let tokens = &file.tokens;
        for index in 0..tokens.len() {
            let token = &tokens[index];
            let previous = index
                .checked_sub(1)
                .and_then(|previous| tokens.get(previous));
            let next = tokens.get(index + 1);
            let is_code_name = token.is_identifier("Code")
                || token.is_identifier("code")
                    && enclosing_literal_type(tokens, index) == Some(VISITOR_REPORT_TYPE);
            let is_field = is_code_name
                && next.is_some_and(|next| next.is_punctuation(":"))
                && previous.is_some_and(|previous| {
                    previous.is_punctuation("{") || previous.is_punctuation(",")
                });
            let is_assignment = token.is_identifier("Code")
                && next.is_some_and(|next| next.is_punctuation("="))
                && previous.is_some_and(|previous| previous.is_punctuation("."));
            if is_field || is_assignment {
                let start = index + 2;
                let end = expression_end(tokens, start, is_assignment);
                self.classify_code_value(file, token.line, &tokens[start..end]);
            }
            let called = || {
                let declared = previous.is_some_and(|previous| previous.is_identifier("func"))
                    || previous.is_some_and(|previous| previous.is_punctuation(")"))
                        && tokens[..index]
                            .iter()
                            .rev()
                            .take_while(|earlier| earlier.line == token.line)
                            .last()
                            .is_some_and(|first| first.is_identifier("func"));
                next.is_some_and(|next| next.is_punctuation("("))
                    && !declared
                    && previous.is_none_or(|previous| !previous.is_punctuation("."))
            };
            let selected_warning = token.is_identifier("Warning")
                && next.is_some_and(|next| next.is_punctuation("("))
                && previous.is_some_and(|previous| previous.is_punctuation("."))
                && index
                    .checked_sub(2)
                    .and_then(|receiver| tokens.get(receiver))
                    .is_some_and(|receiver| receiver.is_identifier("reporting"));
            let code_argument = match token.text.as_str() {
                "fail" | "expressionFinding" if called() => Some(1),
                "scriptInjectionIssuef" if called() => Some(0),
                "Warning" if selected_warning => Some(1),
                _ => None,
            };
            let Some(code_argument) = code_argument else {
                continue;
            };
            let arguments = call_arguments(tokens, index + 1);
            let Some(value) = arguments.get(code_argument) else {
                continue;
            };
            match self.literal_or_constant(file, value) {
                Some(code) => {
                    self.record_code(file, token.line, &code);
                    let rule = match token.text.as_str() {
                        "expressionFinding" => Some(code.clone()),
                        "scriptInjectionIssuef" => Some("script-injection".to_owned()),
                        "Warning" => arguments
                            .first()
                            .and_then(|rule| self.literal_or_constant(file, rule)),
                        _ => None,
                    };
                    if let Some(rule) = rule
                        && !code.is_empty()
                    {
                        self.diagnostics
                            .rule_and_code_pairs
                            .insert(GoRuleAndCode { rule, code });
                    }
                }
                None => self
                    .diagnostics
                    .unrecognized_code_values
                    .push(UnrecognizedCodeValue {
                        location: GoSourceLocation {
                            file: file.relative_path.clone(),
                            line: token.line,
                        },
                        value: joined(value),
                    }),
            }
        }
    }

    fn scan_finding_kinds(&mut self, file: &GoFile) {
        for window in file.tokens.windows(6) {
            if let [kind, open, rule, comma, code, close] = window
                && kind.is_identifier("findingKind")
                && open.is_punctuation("{")
                && rule.kind == GoTokenKind::StringLiteral
                && comma.is_punctuation(",")
                && code.kind == GoTokenKind::StringLiteral
                && close.is_punctuation("}")
            {
                self.record_code(file, code.line, &code.text);
                self.diagnostics.rule_and_code_pairs.insert(GoRuleAndCode {
                    rule: rule.text.clone(),
                    code: code.text.clone(),
                });
            }
        }
    }

    fn scan_problem_rule(&mut self, file: &GoFile) {
        let tokens = &file.tokens;
        let Some(start) = tokens.windows(3).position(|window| {
            window[0].is_identifier("func")
                && window[1].is_identifier("ProblemRule")
                && window[2].is_punctuation("(")
        }) else {
            return;
        };
        let mut index = start;
        let mut cases: Vec<String> = Vec::new();
        while let Some(token) = tokens.get(index) {
            if token.is_identifier("default") {
                break;
            }
            if token.is_identifier("case") {
                cases.clear();
                index += 1;
                while let Some(item) = tokens.get(index) {
                    if item.is_punctuation(":") {
                        break;
                    }
                    if item.kind == GoTokenKind::Identifier && item.text.starts_with("Code") {
                        cases.push(item.text.clone());
                    }
                    index += 1;
                }
            }
            if let [name, assign, value @ ..] = &tokens[index..]
                && name.is_identifier("ruleName")
                && assign.is_punctuation("=")
            {
                for case in &cases {
                    let Some(code) = self
                        .package_constant("actionmeta", case)
                        .map(|constant| constant.value.clone())
                    else {
                        continue;
                    };
                    let rule = match value {
                        [literal, ..] if literal.kind == GoTokenKind::StringLiteral => {
                            literal.text.clone()
                        }
                        _ => code.clone(),
                    };
                    self.diagnostics
                        .rule_and_code_pairs
                        .insert(GoRuleAndCode { rule, code });
                }
            }
            index += 1;
        }
    }

    fn scan_rule_names(&mut self, file: &GoFile) {
        let tokens = &file.tokens;
        for index in 0..tokens.len() {
            let opens_declaration = matches!(
                &tokens[index..],
                [package, dot, type_name, open, ..]
                    if (package.is_identifier("define") && type_name.is_identifier("Rule")
                        || package.is_identifier("checkinputs")
                            && type_name.is_identifier("Descriptor"))
                        && dot.is_punctuation(".")
                        && open.is_punctuation("{")
            );
            if !opens_declaration {
                continue;
            }
            let mut depth = 0_i32;
            let mut cursor = index + 3;
            while let Some(token) = tokens.get(cursor) {
                if token.is_punctuation("{") {
                    depth += 1;
                } else if token.is_punctuation("}") {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                } else if depth == 1
                    && token.is_identifier("Name")
                    && tokens
                        .get(cursor + 1)
                        .is_some_and(|colon| colon.is_punctuation(":"))
                    && let Some(name) = tokens.get(cursor + 2).and_then(|value| {
                        self.literal_or_constant(file, std::slice::from_ref(value))
                    })
                {
                    self.diagnostics.rule_names.insert(name);
                }
                cursor += 1;
            }
        }
    }
}

/// The bundled external tools declare the rule their findings carry in `rule.name` of their
/// manifest.
///
/// - ShellCheck: [`manifest.json`][shellcheck-manifest]
///
/// [shellcheck-manifest]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/bundledproviders/shellcheck/manifest.json
fn bundled_tool_rule_names(checkout: &Path) -> Result<BTreeSet<String>, GoSourceScanError> {
    let directory = checkout.join(BUNDLED_TOOL_PROVIDERS_DIRECTORY);
    let unreadable = |path: &Path, error_kind: ErrorKind| GoSourceScanError::UnreadablePath {
        path: path.to_path_buf(),
        error_kind,
    };
    let mut names = BTreeSet::new();
    for entry in
        std::fs::read_dir(&directory).map_err(|error| unreadable(&directory, error.kind()))?
    {
        let provider = entry
            .map_err(|error| unreadable(&directory, error.kind()))?
            .path();
        let manifest = provider.join(TOOL_PROVIDER_MANIFEST_FILE);
        if !manifest.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&manifest)
            .map_err(|error| unreadable(&manifest, error.kind()))?;
        let value: serde_json::Value = serde_json::from_str(&text)
            .map_err(|_| unreadable(&manifest, ErrorKind::InvalidData))?;
        let name = value
            .get("rule")
            .and_then(|rule| rule.get("name"))
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| unreadable(&manifest, ErrorKind::InvalidData))?;
        names.insert(name.to_owned());
    }
    Ok(names)
}

pub fn scan_go_source_diagnostics(
    checkout: &Path,
) -> Result<GoSourceDiagnostics, GoSourceScanError> {
    let mut files = Vec::new();
    for directory in SCANNED_DIRECTORIES {
        collect_go_files(checkout, &checkout.join(directory), &mut files)?;
    }
    let mut constants_by_package: BTreeMap<String, BTreeMap<String, StringConstant>> =
        BTreeMap::new();
    for file in &files {
        constants_by_package
            .entry(file.package.clone())
            .or_default()
            .extend(string_constants(file));
    }
    let code_constant_names: BTreeMap<(String, String), CodeVisibility> = CODE_CONSTANT_TYPES
        .iter()
        .map(|(package, type_name, visibility)| {
            (
                ((*package).to_owned(), (*type_name).to_owned()),
                *visibility,
            )
        })
        .collect();
    let mut diagnostics = GoSourceDiagnostics::default();
    for (package, constants) in &constants_by_package {
        for constant in constants.values() {
            let Some(visibility) = constant.type_name.as_ref().and_then(|type_name| {
                code_constant_names.get(&(package.clone(), type_name.clone()))
            }) else {
                continue;
            };
            if constant.value.is_empty() {
                continue;
            }
            let codes = match visibility {
                CodeVisibility::Emitted => &mut diagnostics.emitted_codes,
                CodeVisibility::DroppedFromOutput => &mut diagnostics.codes_dropped_from_output,
            };
            codes
                .entry(constant.value.clone())
                .or_default()
                .insert(constant.location.clone());
        }
    }
    let mut context = ScanContext {
        constants_by_package,
        used_read_at_origin_entries: BTreeSet::new(),
        code_constant_names,
        diagnostics: &mut diagnostics,
    };
    for file in &files {
        context.scan_code_positions(file);
        context.scan_finding_kinds(file);
        context.scan_problem_rule(file);
        context.scan_rule_names(file);
        context.diagnostics.string_literals_by_file.insert(
            file.relative_path.clone(),
            concatenated_string_literals(&file.tokens),
        );
    }
    let used_read_at_origin_entries = context.used_read_at_origin_entries;
    diagnostics
        .rule_names
        .extend(bundled_tool_rule_names(checkout)?);
    diagnostics.read_at_origin_entries_without_a_site = CODE_VALUES_READ_AT_THEIR_ORIGIN
        .iter()
        .filter(|entry| !used_read_at_origin_entries.contains(*entry))
        .map(|(path, expression)| format!("{path}: {expression}"))
        .collect();
    diagnostics.unrecognized_code_values.sort();
    Ok(diagnostics)
}
