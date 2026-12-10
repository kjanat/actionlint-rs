import assert from 'node:assert/strict';
import test from 'node:test';
import { noteMarkersByUri, noteText, problemsOf, summaryOf } from '../examples/playground-editor-data.mjs';

const WORKSPACE_ADDRESS = 'file:///workspace/';
const workflowUri = `${WORKSPACE_ADDRESS}.github/workflows/ci.yml`;
const configurationUri = `${WORKSPACE_ADDRESS}.github/actionlint.yaml`;
const pathOfUri = uri => uri.startsWith(WORKSPACE_ADDRESS) ? uri.slice(WORKSPACE_ADDRESS.length) : null;

const range = (startLine, startCharacter, endLine, endCharacter) => ({
	start: { line: startLine, character: startCharacter },
	end: { line: endLine, character: endCharacter },
});

const untrustedValue = {
	range: range(11, 20, 11, 52),
	severity: 1,
	code: 'untrusted-interpolation',
	source: 'actionlint',
	message: 'untrusted input',
	data: { rule: 'script-injection', statement: 'untrusted input', help: null },
};
const repositoryUrl = {
	range: range(6, 14, 6, 52),
	severity: 2,
	code: 'repository-url-in-uses',
	source: 'actionlint',
	message: 'uses names the repository by its github.com URL\n\nhelp: write "actions/checkout@v4"',
	data: {
		rule: 'vendor-lock-in',
		statement: 'uses names the repository by its github.com URL',
		help: 'write "actions/checkout@v4"',
	},
};
const wholeFile = {
	range: range(0, 0, 0, 0),
	severity: 3,
	code: 'unknown-key',
	source: 'actionlint',
	message: 'somewhere in the file',
};
const diagnosticsByUri = new Map([
	[workflowUri, [untrustedValue, repositoryUrl]],
	[configurationUri, [wholeFile]],
]);

test('problems are listed by file, then position, with their statement and help text', () => {
	assert.deepEqual(
		problemsOf(diagnosticsByUri, pathOfUri).map(problem => [
			problem.path,
			problem.line,
			problem.column,
			problem.severity,
			problem.code,
			problem.message,
			problem.help,
		]),
		[
			['.github/actionlint.yaml', 1, 1, 'information', 'unknown-key', 'somewhere in the file', null],
			[
				'.github/workflows/ci.yml',
				7,
				15,
				'warning',
				'vendor-lock-in/repository-url-in-uses',
				'uses names the repository by its github.com URL',
				'write "actions/checkout@v4"',
			],
			[
				'.github/workflows/ci.yml',
				12,
				21,
				'error',
				'script-injection/untrusted-interpolation',
				'untrusted input',
				null,
			],
		],
	);
	assert.deepEqual(problemsOf(diagnosticsByUri, pathOfUri)[1].range, {
		startLineNumber: 7,
		startColumn: 15,
		endLineNumber: 7,
		endColumn: 53,
	});
	const twoAtOnePlace = new Map([
		['untitled:elsewhere', [{ ...repositoryUrl, severity: 2 }]],
		[workflowUri, [{ ...repositoryUrl, severity: 3 }, { ...repositoryUrl, severity: 1 }]],
	]);
	assert.deepEqual(problemsOf(twoAtOnePlace, pathOfUri).map(problem => [problem.path, problem.severity]), [
		[null, 'warning'],
		['.github/workflows/ci.yml', 'error'],
		['.github/workflows/ci.yml', 'information'],
	]);
});

const problemOfSeverity = severity => ({ severity });

test('the summary counts errors and warnings always and information only when there is some', () => {
	assert.deepStrictEqual(summaryOf([], [], 0).problems, {
		counts: [{ severity: 'error', count: 0 }, { severity: 'warning', count: 0 }],
		label: '0 errors, 0 warnings',
	});
	const problems = ['error', 'warning', 'warning', 'information', 'information', 'error', 'error']
		.map(problemOfSeverity);
	assert.deepStrictEqual(summaryOf(problems, [], 0).problems, {
		counts: [
			{ severity: 'error', count: 3 },
			{ severity: 'warning', count: 2 },
			{ severity: 'information', count: 2 },
		],
		label: '3 errors, 2 warnings, 2 information',
	});
	assert.deepStrictEqual(
		summaryOf(['error', 'warning', 'information'].map(problemOfSeverity), [], 0).problems.label,
		'1 error, 1 warning, 1 information',
	);
});

test('the summary names the notes only when there are some', () => {
	assert.deepStrictEqual(
		[[], [{}], [{}, {}]].map(notes => summaryOf([], notes, 0).notes),
		[null, '1 note', '2 notes'],
	);
});

test('the summary names the remote lookups only while some run', () => {
	assert.deepStrictEqual(
		[0, 1, 3].map(retrieving => summaryOf([], [], retrieving).lookups),
		[null, 'Fetching actions…', 'Fetching actions…'],
	);
});

test('notes read as text', () => {
	assert.equal(noteText({ kind: 'analysis-incomplete', reason: 'r' }), 'r');
	const skipped = rules => ({ kind: 'rule-skipped', rules, reason: 'skips the run scripts under shell "fish"' });
	assert.equal(noteText(skipped(['shellcheck'])), 'rule shellcheck skips the run scripts under shell "fish"');
	assert.equal(
		noteText(skipped(['invalid-output-file', 'shellcheck'])),
		'rules invalid-output-file and shellcheck skips the run scripts under shell "fish"',
	);
	assert.equal(
		noteText(skipped(['errexit-status', 'invalid-output-file', 'shellcheck'])),
		'rules errexit-status, invalid-output-file and shellcheck skips the run scripts under shell "fish"',
	);
	assert.equal(
		noteText({ kind: 'rule-not-available-here', rule: 'shellcheck', reason: 'links-gpl-licensed-shell-check' }),
		'rule shellcheck does not run in the browser (links-gpl-licensed-shell-check)',
	);
	assert.equal(
		noteText({ kind: 'plugin-not-available-here', plugin: 'example' }),
		'plugin example does not run in the browser',
	);
	assert.throws(() => noteText({ kind: 'surprise' }), { message: 'unknown incompleteness note kind surprise' });
});

test('the places of a note become information markers of their files', () => {
	const place = (uri, line) => ({ uri, range: range(line, 6, line, 13) });
	const notes = [
		{
			kind: 'rule-skipped',
			rules: ['shellcheck'],
			reason: 'cannot check the run scripts under shell "pwsh"',
			locations: [place(workflowUri, 7), place(workflowUri, 9)],
		},
		{ kind: 'analysis-incomplete', reason: 'no place', locations: [] },
		{ kind: 'rule-not-available-here', rule: 'shellcheck', reason: 'links-gpl-licensed-shell-check' },
	];
	const marker = line => ({
		startLineNumber: line + 1,
		startColumn: 7,
		endLineNumber: line + 1,
		endColumn: 14,
		severity: 2,
		message: 'rule shellcheck cannot check the run scripts under shell "pwsh"',
		code: 'analysis-incomplete',
		source: 'actionlint',
	});
	assert.deepEqual(noteMarkersByUri(notes), new Map([[workflowUri, [marker(7), marker(9)]]]));
});
