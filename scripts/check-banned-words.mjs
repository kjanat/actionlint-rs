import { execFileSync } from 'node:child_process';
import { readFileSync, statSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const directoriesThatHoldNoTextOfOurs = ['upstream/'];
const lockfileNames = new Set(['Cargo.lock', 'mise.lock', 'pnpm-lock.yaml', 'package-lock.json', 'yarn.lock']);

const wordForWhatIsDeclaredOrPromised = ['con', 'tract'].join('');
const wordForWhatSupportsAClaim = ['evi', 'dence'].join('');
const capitalizedWordForWhatSupportsAClaim = ['Evi', 'dence'].join('');

export const bannedWords = [
	{ word: wordForWhatIsDeclaredOrPromised, reason: 'say what is declared or promised, in plain words' },
	{ word: wordForWhatSupportsAClaim, reason: 'say what it is: a source link, a measurement, a reason' },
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
		path: 'crates/actionlint-expression-syntax/src/parser_tests.rs',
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
