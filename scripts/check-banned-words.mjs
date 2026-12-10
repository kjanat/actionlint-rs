import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const directoriesThatHoldNoTextOfOurs = ['upstream/'];
const lockfileNames = new Set(['Cargo.lock', 'mise.lock', 'pnpm-lock.yaml', 'package-lock.json', 'yarn.lock']);

const wordForWhatIsDeclaredOrPromised = ['con', 'tract'].join('');

export const bannedWords = [
	{ word: wordForWhatIsDeclaredOrPromised, reason: 'say what is declared or promised, in plain words' },
];

export const linesThatKeepAnExternalName = [
	{
		path: 'LICENSE',
		line:
			`LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF ${wordForWhatIsDeclaredOrPromised.toUpperCase()},`,
		reason: 'the MIT license is a legal text and stays word for word',
	},
	{
		path: 'crates/actionlint-expression-syntax/src/parser_tests.rs',
		line:
			`const GO_DEPTH_TESTS: &str = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/languages/expressions/typecheck/schema_${wordForWhatIsDeclaredOrPromised}_audit_test.go";`,
		reason: 'the permalink names a file of the Go implementation at a pinned commit',
	},
];

export function bannedWordFindings(files, allowedLines = linesThatKeepAnExternalName) {
	const findings = [];
	for (const { path, text } of files) {
		for (const { word, reason } of bannedWords) {
			if (path.toLowerCase().includes(word)) findings.push({ place: 'path', path, word, reason });
			text.split('\n').forEach((line, index) => {
				if (!line.toLowerCase().includes(word)) return;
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

function trackedTextFiles() {
	const paths = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard'], {
		cwd: root,
		encoding: 'utf8',
	})
		.split('\0')
		.filter((path) => path !== '' && isTextOfOurs(path));
	const files = [];
	for (const path of [...new Set(paths)].sort()) {
		const file = join(root, path);
		if (!existsSync(file)) continue;
		const bytes = readFileSync(file);
		if (isBinary(bytes)) continue;
		files.push({ path, text: bytes.toString('utf8') });
	}
	return files;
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
