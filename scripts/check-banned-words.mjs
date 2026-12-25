import { execFileSync } from 'node:child_process';
import { readFileSync, statSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const directoriesThatHoldNoTextOfOurs = [
	'crates/actionlint-command-line/tests/command_line/fixtures/workflows-of-ten-repositories/',
	'upstream/',
];
const lockfileNames = new Set(['Cargo.lock', 'mise.lock', 'pnpm-lock.yaml', 'package-lock.json', 'yarn.lock']);

const wordForWhatIsDeclaredOrPromised = ['con', 'tract'].join('');
const wordForWhatSupportsAClaim = ['evi', 'dence'].join('');
const capitalizedWordForWhatSupportsAClaim = ['Evi', 'dence'].join('');
const wordForThingsKnownToBeTrue = ['fa', 'cts'].join('');
const wordForWhatSomethingMeans = ['seman', 'tic'].join('');
const capitalizedWordForWhatSomethingMeans = ['Seman', 'tic'].join('');

export const bannedWords = [
	{ word: wordForWhatIsDeclaredOrPromised, reason: 'say what is declared or promised, in plain words' },
	{ word: wordForWhatSupportsAClaim, reason: 'say what it is: a source link, a measurement, a reason' },
	{ word: wordForThingsKnownToBeTrue, reason: 'name what it holds: a call graph, a shell, a list of writes' },
	{ word: wordForWhatSomethingMeans, reason: 'name what it holds: types, contexts, a constant value' },
];

export const linesThatKeepAnExternalName = [
	{
		path: 'LICENSE',
		line:
			`LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF ${wordForWhatIsDeclaredOrPromised.toUpperCase()},`,
		reason: 'the MIT license is a legal text and stays word for word',
	},
	{
		path: 'plugins/rshellcheck/LICENSE',
		line: `    it) with ${wordForWhatIsDeclaredOrPromised}ual assumptions of liability to the recipient, for`,
		reason: 'the GPL is a legal text and stays word for word',
	},
	{
		path: 'plugins/rshellcheck/LICENSE',
		line: `    any liability that these ${wordForWhatIsDeclaredOrPromised}ual assumptions directly impose on`,
		reason: 'the GPL is a legal text and stays word for word',
	},
	{
		path: 'crates/actionlint-github-actions-expressions/src/syntax/parser_tests.rs',
		line:
			`const GO_DEPTH_TESTS: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/expressions/typecheck/schema_${wordForWhatIsDeclaredOrPromised}_audit_test.go";`,
		reason: 'the permalink names a file of the Go implementation at a pinned commit',
	},
	{
		path: 'crates/actionlint-conformance-testing/src/go_diagnostic_inventory/go_source_diagnostics.rs',
		line: `        "string(${wordForWhatSupportsAClaim}.Kind)",`,
		reason: 'the expression is Go source text of the Go implementation',
	},
	{
		path: 'crates/actionlint-conformance-testing/src/go_diagnostic_inventory/go_source_diagnostics.rs',
		line: `        "string(problem.${capitalizedWordForWhatSupportsAClaim}.Kind)",`,
		reason: 'the expression is Go source text of the Go implementation',
	},
	{
		path: 'crates/actionlint-conformance-testing/src/go_diagnostic_inventory/go_source_diagnostics.rs',
		line: `    ("internal/checking/expressions/${wordForWhatSomethingMeans}s.go", "err.Code"),`,
		reason: 'the path names a source file of the Go implementation',
	},
	{
		path: 'crates/actionlint-conformance-testing/src/go_diagnostic_inventory/go_source_diagnostics.rs',
		line: `        "internal/checking/rules/correctness/actioncheck/expression-${wordForWhatSomethingMeans}s.go",`,
		reason: 'the path names a source file of the Go implementation',
	},
	{
		path: 'crates/actionlint-builtin-rules/src/script_interpolation.rs',
		line: `/// - [\`${wordForWhatSomethingMeans}s.go\`, line 212][can-check-interpolation]`,
		reason: 'the link text names a source file of the Go implementation',
	},
	{
		path: 'crates/actionlint-builtin-rules/src/script_interpolation.rs',
		line:
			`/// [can-check-interpolation]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/${wordForWhatSomethingMeans}s.go#L212`,
		reason: 'the permalink names a file of the Go implementation at a pinned commit',
	},
	{
		path: 'crates/actionlint-builtin-rules/src/token_permissions_a_job_needs/commands_that_can_run_git_push.rs',
		line: `    ("${wordForWhatSomethingMeans}-release", &[]),`,
		reason: 'the line names a package of npm',
	},
	{
		path: 'crates/actionlint-builtin-rules/tests/builtin_rules/repository_configuration_inputs.rs',
		line: `/// - [\`repository_${wordForThingsKnownToBeTrue}_test.go\`, line 139][go-test]`,
		reason: 'the link text names a test file of the Go implementation',
	},
	{
		path: 'crates/actionlint-builtin-rules/tests/builtin_rules/repository_configuration_inputs.rs',
		line:
			`/// [go-test]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/repository_${wordForThingsKnownToBeTrue}_test.go#L139`,
		reason: 'the permalink names a file of the Go implementation at a pinned commit',
	},
	{
		path: 'crates/actionlint-conformance-testing/go_diagnostic_inventory.json',
		line:
			`\t\t\t"note": "In an action manifest through expression-${wordForWhatSomethingMeans}s.go:48 and :65; wrapper check.go:330."`,
		reason: 'the note cites a source file of the Go implementation by name',
	},
	{
		path: 'crates/actionlint-conformance-testing/go_diagnostic_inventory.json',
		line: `\t\t\t"source": "internal/checking/expressions/${wordForWhatSomethingMeans}s.go",`,
		reason: 'the path names a source file of the Go implementation',
	},
	{
		path: 'crates/actionlint-conformance-testing/go_diagnostic_inventory.json',
		line:
			`\t\t\t"note": "In an action manifest through expression-${wordForWhatSomethingMeans}s.go:71 and :83; wrapper check.go:330."`,
		reason: 'the note cites a source file of the Go implementation by name',
	},
	{
		path: 'crates/actionlint-conformance-testing/go_diagnostic_inventory.json',
		line:
			`\t\t\t"note": "In an action manifest through expression-${wordForWhatSomethingMeans}s.go:69 and :83; composite step wrapper check.go:330."`,
		reason: 'the note cites a source file of the Go implementation by name',
	},
	{
		path: 'crates/actionlint-conformance-testing/go_diagnostic_inventory.json',
		line: `\t\t\t"note": "Go emits it at Info level (checking/expressions/${wordForWhatSomethingMeans}s.go:210)."`,
		reason: 'the note cites a source file of the Go implementation by name',
	},
	{
		path: 'crates/actionlint-conformance-testing/go_diagnostic_inventory.json',
		line:
			`\t\t\t"note": "one untrusted path; script-interpolation stays silent in Go because script-injection already reported (${wordForWhatSomethingMeans}s.go:212)"`,
		reason: 'the note cites a source file of the Go implementation by name',
	},
	{
		path: 'crates/actionlint-conformance-testing/go_diagnostic_inventory.json',
		line:
			`\t\t\t"note": "In an action manifest through expression-${wordForWhatSomethingMeans}s.go:47 and :63; wrapper check.go:330."`,
		reason: 'the note cites a source file of the Go implementation by name',
	},
	{
		path: 'crates/actionlint-yaml-syntax/tests/yaml_syntax/specification_examples.rs',
		line: `             The ${wordForWhatSomethingMeans}s of the tag`,
		reason: 'the example text of the YAML specification stays word for word',
	},
	{
		path: 'crates/actionlint-yaml-syntax/tests/yaml_syntax/specification_examples.rs',
		line:
			`            r"=VAL <!something> |The ${wordForWhatSomethingMeans}s of the tag\\nabove may be different for\\ndifferent documents.",`,
		reason: 'the example text of the YAML specification stays word for word',
	},
	{
		path: 'Cargo.toml',
		line: `shuck-${wordForWhatSomethingMeans}                                  = "0.2.13"`,
		reason: 'the line names a crate of crates.io',
	},
	{
		path: 'crates/actionlint-run-script-reading/Cargo.toml',
		line: `shuck-${wordForWhatSomethingMeans}                        = { workspace = true }`,
		reason: 'the line names a crate of crates.io',
	},
	{
		path: 'scripts/check-crate-boundaries.mjs',
		line: `\t\t'shuck-${wordForWhatSomethingMeans}',`,
		reason: 'the line names a crate of crates.io',
	},
	{
		path: 'crates/actionlint-run-script-reading/src/run_script_variables.rs',
		line: `use shuck_${wordForWhatSomethingMeans}::{`,
		reason: 'the line names a crate of crates.io',
	},
	{
		path: 'crates/actionlint-run-script-reading/src/run_script_variables.rs',
		line:
			`    BindingKind, CommandId, FlowContext, ScopeId, ${capitalizedWordForWhatSomethingMeans}BuildOptions, TraversalObserver,`,
		reason: 'the line names a type of a crate of crates.io',
	},
	{
		path: 'crates/actionlint-run-script-reading/src/run_script_variables.rs',
		line: `        ${capitalizedWordForWhatSomethingMeans}BuildOptions::default(),`,
		reason: 'the line names a type of a crate of crates.io',
	},
];

const lowerCaseLetter = /\p{Ll}/u;
const letter = /\p{L}/u;

/**
 * A word counts where it starts a word of the text: after a character that is no letter, or as
 * a capitalized part of a name such as `ActionKind`. The same letters inside a longer word pass.
 */
function holdsWord(text, word) {
	const lowered = text.toLowerCase();
	for (let at = lowered.indexOf(word); at !== -1; at = lowered.indexOf(word, at + 1)) {
		const before = at === 0 ? '' : text[at - 1];
		if (!letter.test(before)) return true;
		if (lowerCaseLetter.test(before) && !lowerCaseLetter.test(text[at])) return true;
		if (!lowerCaseLetter.test(before) && !lowerCaseLetter.test(text[at])) return true;
	}
	return false;
}

export function bannedWordFindings(files, allowedLines = linesThatKeepAnExternalName) {
	const findings = [];
	for (const { path, text } of files) {
		for (const { word, reason } of bannedWords) {
			if (holdsWord(path, word)) findings.push({ place: 'path', path, word, reason });
			text.split(/\r?\n/).forEach((line, index) => {
				if (!holdsWord(line, word)) return;
				if (allowedLines.some((allowed) => allowed.path === path && allowed.line === line)) return;
				findings.push({ place: 'line', path, line: index + 1, word, reason });
			});
		}
	}
	return findings;
}

function isTextOfOurs(path) {
	if (directoriesThatHoldNoTextOfOurs.some((directory) => path.startsWith(directory))) return false;
	return !lockfileNames.has(basename(path));
}

function isBinary(bytes) {
	return bytes.subarray(0, 8000).includes(0);
}

/**
 * `git ls-files --others` lists a directory with its own `.git` as one path, and `--cached`
 * lists a file that the working tree lacks.
 */
export function textFilesAmong(paths, directory) {
	const files = [];
	for (const path of [...new Set(paths)].sort()) {
		const file = join(directory, path);
		if (!statSync(file, { throwIfNoEntry: false })?.isFile()) continue;
		const bytes = readFileSync(file);
		if (isBinary(bytes)) continue;
		files.push({ path, text: bytes.toString('utf8') });
	}
	return files;
}

function trackedTextFiles() {
	const paths = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard'], {
		cwd: root,
		encoding: 'utf8',
	})
		.split('\0')
		.filter((path) => path !== '' && isTextOfOurs(path));
	return textFilesAmong(paths, root);
}

function main() {
	const findings = bannedWordFindings(trackedTextFiles());
	if (findings.length === 0) return;
	for (const finding of findings) {
		const place = finding.place === 'path' ? `${finding.path}: the path holds` : `${finding.path}:${finding.line}:`;
		console.error(`${place} banned word "${finding.word}": ${finding.reason}`);
	}
	console.error(`\n${findings.length} places hold a banned word. The list is in scripts/check-banned-words.mjs.`);
	process.exitCode = 1;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main();
