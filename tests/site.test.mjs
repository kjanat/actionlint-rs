import assert from 'node:assert/strict';
import { readdir, readFile } from 'node:fs/promises';
import test from 'node:test';
import { initSync, lintFiles } from '../_site/pkg/actionlint_rs.js';

const site = new URL('../_site/', import.meta.url);

test('Pages artifact contains linked rustdoc and a runnable WASM package', async () => {
	const html = await readFile(new URL('index.html', site), 'utf8');
	assert.ok(html.includes('href="./api/actionlint/index.html"'));
	const docs = await readFile(new URL('api/actionlint/index.html', site), 'utf8');
	assert.ok(docs.includes('check_paths_with_configuration'), 'core API must be included in rustdoc');
	const module = await readFile(new URL('pkg/actionlint_rs_bg.wasm', site));
	initSync({ module });
	const result = lintFiles([{
		path: '.github/workflows/ci.yml',
		text:
			'on: push\npermissions: {}\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ missing.value }}\n',
	}]);
	assert.deepEqual(result.diagnostics.map(diagnostic => diagnostic.rule), ['expression-reference']);
	assert.equal(result.complete, false);
	await readFile(new URL('playground-text-edits.mjs', site));
});

test('all playground links resolve inside root and project Pages deployments', async () => {
	const html = await readFile(new URL('index.html', site), 'utf8');
	const importPath = html.match(/from ['"]([^'"]+)['"]/)?.[1];
	assert.equal(importPath, './pkg/actionlint_rs.js');
	const links = [...html.matchAll(/href="([^"#]+)"/g)].map(match => match[1]);
	for (const base of ['https://example.test/', 'https://example.test/actionlint-rs/']) {
		for (const path of [importPath, ...links]) {
			const url = new URL(path, base);
			assert.ok(url.href.startsWith(base), `${path} must retain the Pages base path`);
			await readFile(new URL(url.href.slice(base.length), site));
		}
		const moduleUrl = new URL(importPath, base);
		const wasmUrl = new URL('actionlint_rs_bg.wasm', moduleUrl);
		assert.equal(wasmUrl.href, `${base}pkg/actionlint_rs_bg.wasm`);
	}
});

test('Pages artifact contains no symbolic links', async () => {
	async function check(directory) {
		for (const entry of await readdir(directory, { withFileTypes: true })) {
			assert.equal(entry.isSymbolicLink(), false, entry.name);
			if (entry.isDirectory()) await check(new URL(`${entry.name}/`, directory));
		}
	}
	await check(site);
});
