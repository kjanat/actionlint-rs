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
});

async function importedPaths(modulePath) {
	const source = await readFile(new URL(modulePath, site), 'utf8');
	return [...source.matchAll(/(?:from '|new URL\(')(\.[^']+)'/g)].map(match =>
		new URL(match[1], new URL(modulePath, site)).href
	);
}

test('the playground page and every module it loads resolve inside root and project Pages deployments', async () => {
	const html = await readFile(new URL('index.html', site), 'utf8');
	const entry = html.match(/<script type="module" src="([^"]+)">/)?.[1];
	assert.equal(entry, './playground-workbench.mjs');
	const modules = (await importedPaths('playground-workbench.mjs')).map(href => href.slice(site.href.length));
	assert.deepEqual(modules, [
		'playground-editor-data.mjs',
		'playground-language-client.mjs',
		'playground-remote-retrieval.mjs',
		'playground-workspace.mjs',
		'playground-language-server-worker.mjs',
	]);
	assert.deepEqual(
		(await importedPaths('playground-language-server-worker.mjs')).map(href => href.slice(site.href.length)),
		['pkg/actionlint_rs.js'],
	);
	for (const module of modules) {
		for (const imported of await importedPaths(module)) await readFile(new URL(imported));
	}
	const links = [...html.matchAll(/href="(\.[^"#]+)"/g)].map(match => match[1]);
	assert.deepEqual(links, ['./api/actionlint/index.html']);
	assert.match(
		html,
		/<link\s+rel="icon"\s+type="image\/svg\+xml"\s+href="https:\/\/cdn\.jsdelivr\.net\/gh\/kjanat\/actionlint@[0-9a-f]{40}\/docs\/assets\/brand\/actionlint-mark\.svg"\s*>/,
	);
	for (const base of ['https://example.test/', 'https://example.test/actionlint-rs/']) {
		for (const path of [entry, ...links, ...modules]) {
			const url = new URL(path, base);
			assert.ok(url.href.startsWith(base), `${path} must retain the Pages base path`);
			await readFile(new URL(url.href.slice(base.length), site));
		}
		const wasmUrl = new URL('actionlint_rs_bg.wasm', new URL('pkg/actionlint_rs.js', base));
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
