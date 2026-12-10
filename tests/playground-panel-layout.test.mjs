import assert from 'node:assert/strict';
import test from 'node:test';
import { clampedPanelHeight, panelHeightAfterKey, panelHeightLimits } from '../examples/playground-panel-layout.mjs';

test('the panel keeps 100 pixels and leaves the editor 100 pixels', () => {
	assert.deepStrictEqual(panelHeightLimits(600), { minimum: 100, maximum: 500 });
	assert.deepStrictEqual(panelHeightLimits(150), { minimum: 100, maximum: 100 });
});

test('a requested panel height is clamped to the limits', () => {
	const limits = { minimum: 100, maximum: 500 };
	assert.deepStrictEqual([40, 100, 250.5, 500, 900].map(height => clampedPanelHeight(height, limits)), [
		100,
		100,
		250.5,
		500,
		500,
	]);
});

test('the arrow keys move the border by 10 pixels, and Home and End move it to the limits', () => {
	const limits = { minimum: 100, maximum: 500 };
	assert.deepStrictEqual(
		['ArrowUp', 'ArrowDown', 'Home', 'End', 'Enter'].map(key => [key, panelHeightAfterKey(key, 300, limits)]),
		[['ArrowUp', 310], ['ArrowDown', 290], ['Home', 100], ['End', 500], ['Enter', null]],
	);
	assert.deepStrictEqual(
		[panelHeightAfterKey('ArrowUp', 495, limits), panelHeightAfterKey('ArrowDown', 105, limits)],
		[500, 100],
	);
});
