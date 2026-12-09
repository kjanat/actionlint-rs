import assert from 'node:assert/strict';
import test from 'node:test';
import {
	markersOf,
	problemsOf,
	quickFixesAt,
	quickFixesForTheCheckedText,
	summaryOf,
} from '../examples/playground-editor-data.mjs';

const position = (line, column) => ({ line, column });
const location = (file, start, end) => ({ file, byteSpan: { start: 0, end: 0 }, start, end });
const range = (startLineNumber, startColumn, endLineNumber, endColumn) => ({
	startLineNumber,
	startColumn,
	endLineNumber,
	endColumn,
});

const workflow = '.github/workflows/ci.yml';
const fix = (title, applicability, edits) => ({ title, applicability, edits });
const untrustedValue = {
	rule: 'script-injection',
	code: 'untrusted-interpolation',
	severity: 'error',
	message: 'untrusted input',
	help: null,
	location: location(workflow, position(12, 21), position(12, 53)),
	reportedThrough: [location('caller.yml', position(3, 5), position(3, 9)), location(null, null, null)],
	fixes: [],
};
const repositoryUrl = {
	rule: 'vendor-lock-in',
	code: 'repository-url-in-uses',
	severity: 'warning',
	message: 'uses names the repository by its github.com URL',
	help: 'write "actions/checkout@v4"',
	location: location(workflow, position(7, 15), position(7, 53)),
	reportedThrough: [],
	fixes: [
		fix('Write "actions/checkout@v4"', 'safe', [{
			location: location(workflow, position(7, 15), position(7, 53)),
			replacement: 'actions/checkout@v4',
		}]),
		fix('Swap the arguments', 'needs-review', [{
			location: location('other.yml', position(1, 1), position(1, 3)),
			replacement: 'x',
		}]),
		fix('Edit an unknown file', 'safe', [{ location: location(null, null, null), replacement: '' }]),
	],
};
const wholeFile = {
	rule: 'configuration',
	code: 'unknown-key',
	severity: 'information',
	message: 'somewhere in the file',
	help: null,
	location: location('.github/actionlint.yaml', null, null),
	reportedThrough: [],
	fixes: [],
};
const diagnostics = [untrustedValue, repositoryUrl, wholeFile];

test('the markers of a file hold its findings with severity, code and call sites', () => {
	assert.deepEqual(markersOf(diagnostics, workflow), [
		{
			...range(12, 21, 12, 53),
			severity: 8,
			message: 'untrusted input',
			code: 'script-injection/untrusted-interpolation',
			source: 'actionlint',
			relatedLocations: [{
				path: 'caller.yml',
				message: 'reported through caller.yml:3:5',
				...range(3, 5, 3, 9),
			}],
		},
		{
			...range(7, 15, 7, 53),
			severity: 4,
			message: 'uses names the repository by its github.com URL\n\nhelp: write "actions/checkout@v4"',
			code: 'vendor-lock-in/repository-url-in-uses',
			source: 'actionlint',
			relatedLocations: [],
		},
	]);
	assert.deepEqual(
		markersOf(diagnostics, '.github/actionlint.yaml').map(marker => [marker.severity, marker.endColumn]),
		[
			[2, 1],
		],
	);
	assert.deepEqual(markersOf(diagnostics, 'unrelated.yml'), []);
});

test('quick fixes are offered where the selection touches the finding', () => {
	assert.deepEqual(quickFixesAt(diagnostics, workflow, range(7, 20, 7, 20)), [
		{
			title: 'Write "actions/checkout@v4"',
			preferred: true,
			code: 'vendor-lock-in/repository-url-in-uses',
			edits: [{ path: workflow, range: range(7, 15, 7, 53), text: 'actions/checkout@v4' }],
		},
		{
			title: 'Swap the arguments (review)',
			preferred: false,
			code: 'vendor-lock-in/repository-url-in-uses',
			edits: [{ path: 'other.yml', range: range(1, 1, 1, 3), text: 'x' }],
		},
	]);
	assert.equal(quickFixesAt(diagnostics, workflow, range(7, 53, 7, 60)).length, 2);
	assert.equal(quickFixesAt(diagnostics, workflow, range(7, 1, 7, 15)).length, 2);
	assert.deepEqual(quickFixesAt(diagnostics, workflow, range(7, 54, 7, 60)), []);
	assert.deepEqual(quickFixesAt(diagnostics, workflow, range(6, 1, 7, 14)), []);
	assert.deepEqual(quickFixesAt(diagnostics, workflow, range(8, 1, 9, 1)), []);
	assert.deepEqual(quickFixesAt(diagnostics, workflow, range(12, 30, 12, 30)), []);
	assert.deepEqual(quickFixesAt(diagnostics, 'other.yml', range(1, 1, 99, 1)), []);
});

test('a quick fix is offered only while every file it edits holds the checked text', () => {
	const fixes = quickFixesAt(diagnostics, workflow, range(7, 20, 7, 20));
	const titles = holdsTheCheckedText => quickFixesForTheCheckedText(fixes, holdsTheCheckedText).map(fix => fix.title);
	assert.deepEqual(titles(() => true), ['Write "actions/checkout@v4"', 'Swap the arguments (review)']);
	assert.deepEqual(titles(path => path === workflow), ['Write "actions/checkout@v4"']);
	assert.deepEqual(titles(path => path === 'other.yml'), ['Swap the arguments (review)']);
	assert.deepEqual(titles(() => false), []);
});

test('problems are listed by file, then position, with their statement and help text', () => {
	assert.deepEqual(
		problemsOf(diagnostics).map(problem => [
			problem.path,
			problem.line,
			problem.column,
			problem.code,
			problem.message,
			problem.help,
		]),
		[
			['.github/actionlint.yaml', 1, 1, 'configuration/unknown-key', 'somewhere in the file', null],
			[
				workflow,
				7,
				15,
				'vendor-lock-in/repository-url-in-uses',
				'uses names the repository by its github.com URL',
				'write "actions/checkout@v4"',
			],
			[workflow, 12, 21, 'script-injection/untrusted-interpolation', 'untrusted input', null],
		],
	);
	const twoAtOnePlace = [
		{ ...repositoryUrl, severity: 'information' },
		{ ...repositoryUrl, severity: 'error' },
		{ ...repositoryUrl, severity: 'warning', location: location(null, null, null) },
	];
	assert.deepEqual(problemsOf(twoAtOnePlace).map(problem => [problem.path, problem.severity]), [
		[null, 'warning'],
		[workflow, 'error'],
		[workflow, 'information'],
	]);
});

test('the summary counts findings and words completeness and lookups', () => {
	const result = { diagnostics, incompleteness: [] };
	assert.deepEqual(summaryOf(result, 0), {
		errors: 1,
		warnings: 1,
		information: 1,
		completeness: 'analysis complete',
		lookups: '',
	});
	assert.equal(summaryOf({ diagnostics: [], incompleteness: [{}] }, 1).completeness, 'analysis incomplete: 1 note');
	assert.equal(
		summaryOf({ diagnostics: [], incompleteness: [{}, {}] }, 1).completeness,
		'analysis incomplete: 2 notes',
	);
	assert.equal(summaryOf(result, 1).lookups, 'retrieving 1 remote answer');
	assert.equal(summaryOf(result, 3).lookups, 'retrieving 3 remote answers');
});
