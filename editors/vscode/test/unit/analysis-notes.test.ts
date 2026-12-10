import assert from 'node:assert/strict';
import test from 'node:test';
import {
	type AnalysisNote,
	parsedAnalysisNotes,
	statusBarPresentation,
	wordedNote,
} from '../../src/shared/analysis-notes.ts';

const LOCATION = {
	uri: 'file:///workspace/.github/workflows/ci.yml',
	range: { start: { line: 4, character: 14 }, end: { line: 4, character: 37 } },
};

test('each kind of analysis note the server sends is read with its fields', () => {
	const params = {
		notes: [
			{ kind: 'analysis-incomplete', reason: 'actions/checkout@v4 was not retrieved', locations: [LOCATION] },
			{ kind: 'rule-skipped', rules: ['shellcheck'], reason: 'needs ShellCheck', locations: [] },
			{ kind: 'rule-not-available-here', rule: 'shellcheck', reason: 'links-gpl-licensed-shell-check' },
			{ kind: 'plugin-not-available-here', plugin: 'step-name-required' },
		],
	};
	assert.deepStrictEqual(parsedAnalysisNotes(params), { kind: 'notes', notes: params.notes });
	assert.deepStrictEqual(parsedAnalysisNotes({ notes: [] }), { kind: 'notes', notes: [] });
});

test('a notes payload of an unknown shape is unreadable as a whole', () => {
	const payloads = [
		undefined,
		{ notes: 'none' },
		{ notes: [{ kind: 'surprise' }] },
		{ notes: [{ kind: 'analysis-incomplete', reason: 'r', locations: [{ uri: 'file:///a' }] }] },
		{ notes: [{ kind: 'rule-skipped', rules: [3], reason: 'r', locations: [] }] },
	];
	assert.deepStrictEqual(payloads.map(payload => parsedAnalysisNotes(payload).kind), [
		'unreadable',
		'unreadable',
		'unreadable',
		'unreadable',
		'unreadable',
	]);
});

test('a note is worded like the server words it', () => {
	const notes: AnalysisNote[] = [
		{ kind: 'analysis-incomplete', reason: 'actions/checkout@v4 was not retrieved', locations: [] },
		{ kind: 'rule-skipped', rules: ['shellcheck'], reason: 'needs ShellCheck', locations: [] },
		{ kind: 'rule-skipped', rules: ['a', 'b', 'c'], reason: 'need a plugin', locations: [] },
		{ kind: 'rule-skipped', rules: [], reason: 'nothing ran', locations: [] },
		{ kind: 'rule-not-available-here', rule: 'shellcheck', reason: 'links-gpl-licensed-shell-check' },
		{ kind: 'plugin-not-available-here', plugin: 'step-name-required' },
	];
	assert.deepStrictEqual(notes.map(wordedNote), [
		'actions/checkout@v4 was not retrieved',
		'rule shellcheck needs ShellCheck',
		'rules a, b and c need a plugin',
		'nothing ran',
		'rule shellcheck does not run here (links-gpl-licensed-shell-check)',
		'plugin step-name-required does not run here',
	]);
});

test('the status bar shows a warning glyph and the count only when notes exist', () => {
	const note: AnalysisNote = { kind: 'plugin-not-available-here', plugin: 'p' };
	assert.deepStrictEqual(
		[
			statusBarPresentation([], 'actionlint WebAssembly server'),
			statusBarPresentation([note], 'actionlint WebAssembly server'),
			statusBarPresentation([note, note], 'actionlint WebAssembly server'),
		],
		[
			{ text: 'actionlint', tooltip: 'actionlint WebAssembly server\nThe analysis is complete.' },
			{
				text: '$(warning) actionlint 1',
				tooltip: 'actionlint WebAssembly server\n1 analysis note: the analysis left parts out. Click to list them.',
			},
			{
				text: '$(warning) actionlint 2',
				tooltip: 'actionlint WebAssembly server\n2 analysis notes: the analysis left parts out. Click to list them.',
			},
		],
	);
});
