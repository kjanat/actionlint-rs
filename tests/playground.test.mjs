import assert from 'node:assert/strict';
import test from 'node:test';
import {
	editedText,
	filesAndConfiguration,
	locationText,
	noteText,
	offsetOf,
	placedEdits,
} from '../examples/playground-text-edits.mjs';

const position = (line, column) => ({ line, column });
const location = (file, start, end) => ({ file, byteSpan: { start: 0, end: 0 }, start, end });

test('positions become UTF-16 offsets and clamp to the text', () => {
	const text = 'ab\n🦀x\n';
	assert.equal(offsetOf(text, position(1, 1)), 0);
	assert.equal(offsetOf(text, position(2, 3)), 5);
	assert.equal(offsetOf(text, position(2, 99)), text.length);
	assert.equal(offsetOf(text, position(9, 1)), text.length);
});

test('a fix applies its edits per file from the last edit back', () => {
	const fix = {
		title: 'Swap',
		applicability: 'needs-review',
		edits: [
			{ location: location('a.yml', position(1, 1), position(1, 3)), replacement: 'second' },
			{ location: location('a.yml', position(1, 5), position(1, 7)), replacement: 'first' },
			{ location: location('b.yml', position(1, 1), position(1, 1)), replacement: '# ' },
		],
	};
	const edits = placedEdits(fix);
	assert.deepEqual([...edits.keys()], ['a.yml', 'b.yml']);
	assert.equal(editedText('xx, yy', edits.get('a.yml')), 'second, first');
	assert.equal(editedText('on: push', edits.get('b.yml')), '# on: push');
	assert.equal(
		placedEdits({ edits: [{ location: location(null, position(1, 1), position(1, 1)), replacement: '' }] }),
		null,
	);
	assert.equal(
		placedEdits({ edits: [{ location: location('a.yml', null, position(1, 1)), replacement: '' }] }),
		null,
	);
});

test('notes and locations read as text', () => {
	assert.equal(noteText({ kind: 'analysis-incomplete', reason: 'r' }), 'r');
	assert.equal(
		noteText({ kind: 'rule-not-available-here', rule: 'shellcheck', reason: 'links-gpl-licensed-shell-check' }),
		'rule shellcheck does not run in the browser (links-gpl-licensed-shell-check)',
	);
	assert.equal(
		noteText({ kind: 'rule-limited-here', rule: 'executable-bit', reason: 'needs-git-file-modes' }),
		'rule executable-bit reports less in the browser (needs-git-file-modes)',
	);
	assert.equal(
		noteText({ kind: 'plugin-not-available-here', plugin: 'example' }),
		'plugin example does not run in the browser',
	);
	assert.throws(() => noteText({ kind: 'surprise' }), { message: 'unknown incompleteness note kind surprise' });
	assert.equal(locationText(location('a.yml', position(3, 4), position(3, 5))), 'a.yml:3:4');
	assert.equal(locationText(location(null, null, null)), 'unknown file');
});

test('the configuration file is passed apart from the other files', () => {
	const workflow = { path: '.github/workflows/ci.yml', text: 'on: push\n' };
	const configuration = { path: '.github/actionlint.toml', text: '' };
	assert.deepEqual(filesAndConfiguration([workflow, configuration]), { files: [workflow], configuration });
	assert.deepEqual(filesAndConfiguration([workflow]), { files: [workflow], configuration: null });
	const nested = { path: 'sub/.github/actionlint.yaml', text: '' };
	assert.deepEqual(filesAndConfiguration([nested]), { files: [nested], configuration: null });
});
