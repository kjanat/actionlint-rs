import assert from 'node:assert/strict';
import { readdir, readFile } from 'node:fs/promises';
import test from 'node:test';
import { initSync, lintFiles } from '../pkg/actionlint_rs.js';

const site = new URL('../_site/', import.meta.url);
const html = await readFile(new URL('index.html', site), 'utf8');
const HASHED_ASSET = /^assets\/[\w.-]+-[\w-]{8}\.(?:js|css|wasm|ttf|svg)$/;

const isRelative = address => !/^[a-z][a-z\d+.-]*:/i.test(address) && !address.startsWith('#');

function addressesIn(path, text) {
	if (path.endsWith('.html')) {
		return [...text.matchAll(/\s(?:src|href)="([^"]+)"/g)].map(match => match[1]).filter(isRelative);
	}
	if (path.endsWith('.css')) {
		return [...text.matchAll(/url\(([^)]+)\)/g)].map(match => match[1]).filter(isRelative);
	}
	if (path.endsWith('.js')) {
		const dependencyLists = [...text.matchAll(/m\.f=\[([^\]]*)\]/g)]
			.flatMap(match => [...match[1].matchAll(/"([^"]+)"/g)].map(entry => entry[1]));
		return [
			...[...text.matchAll(/new URL\(`([^`]+)`,import\.meta\.url\)/g)].map(match => match[1]),
			...[...text.matchAll(/import\(`(\.\/[^`]+)`\)/g)].map(match => match[1]),
			...[...text.matchAll(/(?:from|import)"(\.\/[^"]+)"/g)].map(match => match[1]),
			...dependencyLists,
		].filter(isRelative);
	}
	return [];
}

async function filesReachedFromThePage(base) {
	const reached = new Set();
	const outside = [];
	const pending = [base];
	while (pending.length > 0) {
		const address = pending.pop();
		if (!address.startsWith(base)) {
			outside.push(address);
			continue;
		}
		const path = address.slice(base.length) || 'index.html';
		if (reached.has(path)) continue;
		const text = await readFile(new URL(path, site), 'utf8');
		reached.add(path);
		if (!path.startsWith('api/')) pending.push(...addressesIn(path, text).map(found => new URL(found, address).href));
	}
	return { paths: [...reached].sort(), outside };
}

async function filesUnder(directory) {
	const entries = await readdir(new URL(directory, site), { withFileTypes: true });
	return entries.map(entry => `${directory}${entry.name}`).sort();
}

test('every file the page loads lies inside a root and a project Pages deployment', async () => {
	const atTheRoot = await filesReachedFromThePage('https://example.test/');
	const inAProject = await filesReachedFromThePage('https://example.test/actionlint-rs/');
	assert.deepStrictEqual(atTheRoot.outside, []);
	assert.deepStrictEqual(inAProject.outside, []);
	assert.deepStrictEqual(inAProject.paths, atTheRoot.paths);
	assert.deepStrictEqual(
		atTheRoot.paths,
		['api/actionlint/index.html', ...await filesUnder('assets/'), 'index.html'].sort(),
	);
});

test('every asset name holds a content hash', async () => {
	assert.deepStrictEqual((await filesUnder('assets/')).filter(path => !HASHED_ASSET.test(path)), []);
});

test('the page links the Rust API documentation, and it holds the core API', async () => {
	assert.deepStrictEqual(
		[...html.matchAll(/<a href="(\.[^"]+)">([^<]+)<\/a>/g)].map(match => [match[1], match[2]]),
		[['./api/actionlint/index.html', 'Rust API documentation']],
	);
	const documentation = await readdir(new URL('api/actionlint/', site));
	assert.deepStrictEqual(
		documentation.filter(name => name === 'fn.check_paths_with_configuration.html'),
		['fn.check_paths_with_configuration.html'],
	);
});

test('the WebAssembly module of the artifact checks a workflow', async () => {
	const modules = (await filesUnder('assets/')).filter(path => path.endsWith('.wasm'));
	assert.deepStrictEqual(modules.map(path => path.replace(/-[\w-]{8}\.wasm$/, '.wasm')), [
		'assets/actionlint_rs_bg.wasm',
	]);
	initSync({ module: await readFile(new URL(modules[0], site)) });
	const result = lintFiles([{
		path: '.github/workflows/ci.yml',
		text: [
			'on: push',
			'permissions: {}',
			'jobs:',
			'  test:',
			'    runs-on: ubuntu-latest',
			'    steps:',
			'      - run: echo ${{ missing.value }}',
			'',
		].join('\n'),
	}]);
	assert.deepStrictEqual(result.diagnostics.map(diagnostic => diagnostic.rule), ['expression-reference']);
	assert.strictEqual(result.complete, true);
});

test('the Pages artifact disables Jekyll and contains no symbolic links', async () => {
	assert.strictEqual(await readFile(new URL('.nojekyll', site), 'utf8'), '');
	async function symbolicLinksUnder(directory) {
		const found = [];
		for (const entry of await readdir(directory, { withFileTypes: true })) {
			if (entry.isSymbolicLink()) found.push(entry.name);
			else if (entry.isDirectory()) found.push(...await symbolicLinksUnder(new URL(`${entry.name}/`, directory)));
		}
		return found;
	}
	assert.deepStrictEqual(await symbolicLinksUnder(site), []);
});
