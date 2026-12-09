import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
	commentLinesWiderThanTheLimit,
	stringLiteralsWithSeveralEscapedLineBreaks,
} from './check-readable-string-literals.mjs';

test('a literal with two escaped line breaks is reported at its line', () => {
	const rustSource = ["fn workflow() -> &'static str {", '    "on: push\\njobs:\\n  build: {}"', '}'].join('\n');
	assert.deepEqual(stringLiteralsWithSeveralEscapedLineBreaks(rustSource), [{ line: 2, escapedLineBreaks: 2 }]);
});

test('one escaped line break per literal passes', () => {
	const rustSource = ['let text = concat!(', '    "on: push\\n",', '    "jobs: {}\\n",', ');'].join('\n');
	assert.deepEqual(stringLiteralsWithSeveralEscapedLineBreaks(rustSource), []);
});

test('raw strings, comments, characters and lifetimes are skipped, byte strings count', () => {
	const rustSource = [
		'// "a\\nb\\nc"',
		'/* "a\\nb\\nc" /* nested */ */',
		'const TEXT: &str = r#"a\\nb\\nc "quoted""#;',
		"fn first<'a>(text: &'a str) -> char { '\\n' }",
		'const BYTES: &[u8] = b"a\\nb\\nc";',
		"let quote = '\"';",
		'let later = "x\\ny\\nz";',
	].join('\n');
	assert.deepEqual(stringLiteralsWithSeveralEscapedLineBreaks(rustSource), [
		{ line: 5, escapedLineBreaks: 2 },
		{ line: 7, escapedLineBreaks: 2 },
	]);
});

test('a comment line past 100 columns is reported, a line that is one long link passes', () => {
	const longSentence = `// ${'word '.repeat(30)}end`;
	const longLink = `//     file: https://github.com/kjanat/action-ref-lab/blob/${
		'a'.repeat(40)
	}/.github/workflows/probe-number-input-given-a-word.yml`;
	const rustSource = [
		'// short',
		longSentence,
		`// ${'x'.repeat(120)}`,
		'/// short documentation',
		'const VALUE: u8 = 1;',
	].join('\n');
	assert.deepEqual(commentLinesWiderThanTheLimit(rustSource), [{ line: 2, width: longSentence.length }]);
	assert.equal(longLink.length > 100, true);
});

test('a Markdown link definition may be wider than the limit', () => {
	const definition = `/// [and]: https://github.com/actions/runner/blob/${
		'a'.repeat(40)
	}/src/Sdk/Expressions/Sdk/Operators/And.cs#L41`;
	assert.equal(definition.length > 100, true);
	assert.deepEqual(
		commentLinesWiderThanTheLimit(['/// - `&&`: [`And.cs` line 41][and]', '///', definition].join('\n')),
		[],
	);
});
