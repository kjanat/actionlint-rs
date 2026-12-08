import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { initSync, lintText } from '../pkg/actionlint_rs.js';

const root = fileURLToPath(new URL('../', import.meta.url));
const binary = fileURLToPath(
	new URL(`../target/debug/actionlint${process.platform === 'win32' ? '.exe' : ''}`, import.meta.url),
);
const wasm = readFileSync(new URL('../pkg/actionlint_rs_bg.wasm', import.meta.url));
initSync({ module: wasm });

test('web-target WASM exports a synchronous structured lintText API', () => {
	const result = lintText('on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok\n');
	assert.deepEqual(result.diagnostics, []);
	assert.equal(result.coverage.complete, false);
	assert.ok(result.coverage.supported.length > 0);
	assert.ok(result.coverage.unsupported.length > 0);
});

test('WASM labels diagnostics and remains usable after malformed input', () => {
	const result = lintText('jobs: [', 'broken.yaml');
	assert.ok(result.diagnostics.length > 0);
	assert.ok(result.diagnostics.every(d => d.filepath === 'broken.yaml'));
	const after = lintText('on: push\njobs: {}\n');
	assert.equal(after.coverage.complete, false);
});

test('native CLI and web-target WASM produce identical results for every trial fixture', () => {
	const fixtures = new URL('./fixtures/', import.meta.url);
	const manifest = JSON.parse(readFileSync(new URL('manifest.json', fixtures), 'utf8'));
	const files = [...new Set(manifest.fixtures.map(fixture => fixture.file))];
	assert.ok(files.length >= 8, 'representative fixtures must be present');
	for (const file of files) {
		const source = readFileSync(new URL(file, fixtures), 'utf8');
		const native = spawnSync(binary, ['first-slice-lint-text', '--format', 'json', '--stdin-filename', file, '-'], {
			cwd: root,
			input: source,
			encoding: 'utf8',
			shell: false,
			timeout: 30_000,
		});
		assert.ifError(native.error);
		assert.equal(native.signal, null);
		assert.ok(native.status === 0 || native.status === 1, native.stderr);
		const expected = JSON.parse(native.stdout);
		const actual = lintText(source, file);
		assert.deepEqual(actual, expected, file);
		assert.equal(native.status, Number(actual.diagnostics.length > 0), file);
	}
});
