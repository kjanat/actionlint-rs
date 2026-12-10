import assert from 'node:assert/strict';
import { test } from 'node:test';

import { bannedWordFindings, bannedWords } from './check-banned-words.mjs';

const [{ word, reason }] = bannedWords;
const capitalized = word[0].toUpperCase() + word.slice(1);

const lineFinding = (path, line) => ({ place: 'line', path, line, word, reason });

test('a banned word in prose, in identifiers and in upper case is reported with its line', () => {
	const text = [
		'/// An action reads its inputs.',
		`/// Each action keeps its ${word}.`,
		`pub enum Action${capitalized} {}`,
		`fn action_${word}() {}`,
		`const CALL_${word.toUpperCase()}S: u8 = 0;`,
	].join('\n');
	assert.deepStrictEqual(bannedWordFindings([{ path: 'crates/probe/src/lib.rs', text }], []), [
		lineFinding('crates/probe/src/lib.rs', 2),
		lineFinding('crates/probe/src/lib.rs', 3),
		lineFinding('crates/probe/src/lib.rs', 4),
		lineFinding('crates/probe/src/lib.rs', 5),
	]);
});

test('a banned word in a file path is reported', () => {
	const path = `crates/probe/probes/call-${word}s/probe.yml`;
	assert.deepStrictEqual(bannedWordFindings([{ path, text: 'on: push' }], []), [
		{ place: 'path', path, word, reason },
	]);
});

test('an allowed line passes and the same text elsewhere is reported', () => {
	const kept = `const LINK: &str = "https://github.com/octo/repository/blob/0000000/${word}_test.go";`;
	const allowed = [{ path: 'crates/probe/src/links.rs', line: kept, reason: 'a permalink to a pinned commit' }];
	const files = [
		{ path: 'crates/probe/src/links.rs', text: kept },
		{ path: 'crates/probe/src/other.rs', text: kept },
	];
	assert.deepStrictEqual(bannedWordFindings(files, allowed), [lineFinding('crates/probe/src/other.rs', 1)]);
});

test('a file without a banned word passes', () => {
	const text = ['/// An action declares inputs and outputs.', 'pub struct ActionInterface;'].join('\n');
	assert.deepStrictEqual(bannedWordFindings([{ path: 'crates/probe/src/lib.rs', text }], []), []);
});
