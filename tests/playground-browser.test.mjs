import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { chromium } from 'playwright-core';

const site = new URL('../_site/', import.meta.url);
const PLAYGROUND_ORIGIN = 'https://playground.test';
const SETUP_NODE_COMMIT = '49933ea5288caeca8642d1e84afbd3f7d6820020';
const SETUP_NODE_MANIFEST = `name: Setup Node.js environment
description: Set up Node.js
inputs:
  node-version:
    description: Version spec of the version to use
runs:
  using: node24
  main: dist/setup/index.js
`;
const MEDIA_TYPES = new Map([
	['html', 'text/html; charset=utf-8'],
	['mjs', 'text/javascript; charset=utf-8'],
	['js', 'text/javascript; charset=utf-8'],
	['wasm', 'application/wasm'],
]);

async function openPlayground(browser, { missingPaths = [] } = {}) {
	const context = await browser.newContext({ viewport: { width: 1400, height: 900 } });
	const page = await context.newPage();
	const requestsToGitHub = [];
	const pageErrors = [];
	const consoleMessages = [];
	page.on('pageerror', error => pageErrors.push(error.message));
	page.on('console', message => consoleMessages.push([message.type(), message.text()]));
	await context.route(`${PLAYGROUND_ORIGIN}/**`, async route => {
		const path = new URL(route.request().url()).pathname.slice(1) || 'index.html';
		if (missingPaths.includes(path)) return route.fulfill({ status: 404 });
		const body = await readFile(new URL(path, site));
		await route.fulfill({ body, contentType: MEDIA_TYPES.get(path.slice(path.lastIndexOf('.') + 1)) });
	});
	const answerFromGitHub = (body, contentType) => async route => {
		requestsToGitHub.push(route.request().url());
		await route.fulfill({ body, contentType, headers: { 'access-control-allow-origin': '*' } });
	};
	await context.route(
		'https://api.github.com/repos/actions/setup-node/commits/v4',
		answerFromGitHub(SETUP_NODE_COMMIT, 'application/vnd.github.sha'),
	);
	await context.route(
		`https://raw.githubusercontent.com/actions/setup-node/${SETUP_NODE_COMMIT}/action.yml`,
		answerFromGitHub(SETUP_NODE_MANIFEST, 'text/plain; charset=utf-8'),
	);
	await page.goto(`${PLAYGROUND_ORIGIN}/`);
	return { page, requestsToGitHub, pageErrors, consoleMessages };
}

const problemCodes = page => page.locator('#problems .problem-row .code').allTextContents();
const fileNames = page => page.locator('#file-tree .tree-row .name').allTextContents();
const editorText = page => page.evaluate(() => globalThis.monaco.editor.getEditors()[0].getModel().getValue());

async function afterTheCheck(page) {
	await page.locator('#problems li').first().waitFor();
	await page.waitForFunction(() =>
		document.getElementById('status-lookups').textContent === ''
		&& document.getElementById('status-counts').textContent.includes('errors')
	);
}

async function withPlayground(run) {
	const browser = await chromium.launch({ channel: 'chrome' });
	try {
		const opened = await openPlayground(browser);
		await afterTheCheck(opened.page);
		await run(opened);
		assert.deepEqual(opened.pageErrors, []);
	} finally {
		await browser.close();
	}
}

test('the playground checks the sample with ShellCheck and a remote action manifest', async () => {
	await withPlayground(async ({ page, requestsToGitHub }) => {
		assert.deepEqual(await problemCodes(page), [
			'vendor-lock-in/repository-url-in-uses',
			'unknown-input/input-not-declared-by-action',
			'unknown-input/input-not-declared-by-action',
			'swapped-startswith-endswith-arguments/literal-searched-for-computed-affix',
			'script-injection/untrusted-interpolation',
			'shellcheck/shellcheck-error',
			'shellcheck/shellcheck-information',
			'shellcheck/shellcheck-information',
		]);
		const secondProblem = page.locator('#problems .problem-row').nth(1);
		assert.equal(
			await secondProblem.locator('.message').textContent(),
			'input "node_version" is not declared by action "actions/setup-node@v4"',
		);
		assert.equal(await secondProblem.locator('.help').textContent(), 'help: it accepts "node-version"');
		const problemWithoutHelp = page.locator('#problems .problem-row').filter({
			hasText: 'shellcheck/shellcheck-error',
		});
		assert.equal(await problemWithoutHelp.count(), 1);
		assert.equal(await problemWithoutHelp.locator('.help').count(), 0);
		assert.deepEqual(requestsToGitHub, [
			'https://api.github.com/repos/actions/setup-node/commits/v4',
			`https://raw.githubusercontent.com/actions/setup-node/${SETUP_NODE_COMMIT}/action.yml`,
		]);
		assert.equal(await page.locator('#status-counts').textContent(), '3 errors, 3 warnings, 2 information');
		assert.equal(await page.locator('#status-completeness').textContent(), 'analysis incomplete: 2 notes');
		assert.equal(await page.locator('#problems-tab').textContent(), 'Problems (8)');

		await page.locator('#notes-tab').click();
		assert.deepEqual(await page.locator('#notes li').allTextContents(), [
			'"https://github.com/actions/checkout@v4" names a host other than github.com, so its contract is unknown',
			'rule executable-bit reports less in the browser (needs-git-file-modes)',
		]);
		assert.equal(await page.locator('#problems').isHidden(), true);

		const markers = await page.evaluate(() =>
			globalThis.monaco.editor.getModelMarkers({ owner: 'actionlint' }).map(marker => [
				marker.startLineNumber,
				marker.code,
			])
		);
		assert.deepEqual(markers[0], [7, 'vendor-lock-in/repository-url-in-uses']);
		assert.equal(markers.length, 8);
		const markerMessages = await page.evaluate(() =>
			globalThis.monaco.editor.getModelMarkers({ owner: 'actionlint' }).map(marker => marker.message)
		);
		assert.equal(
			markerMessages[0],
			'uses names the repository by its github.com URL, and GitHub Actions reads only owner/repo[/path]@ref\n\nhelp: write "actions/checkout@v4"',
		);
	});
});

test('a click on a problem selects its text, and a quick fix rewrites the file', async () => {
	await withPlayground(async ({ page }) => {
		await page.locator('#problems .problem-row').first().click();
		const selected = await page.evaluate(() => {
			const editor = globalThis.monaco.editor.getEditors()[0];
			return editor.getModel().getValueInRange(editor.getSelection());
		});
		assert.equal(selected, 'https://github.com/actions/checkout@v4');

		await page.keyboard.press('Control+.');
		await page.getByText('Write "actions/checkout@v4"', { exact: true }).click();
		await page.waitForFunction(() => document.getElementById('problems-tab').textContent === 'Problems (7)');
		assert.ok((await editorText(page)).includes('      - uses: actions/checkout@v4\n'));
		assert.ok(!(await problemCodes(page)).includes('vendor-lock-in/repository-url-in-uses'));
	});
});

test('files are created, renamed, deleted and kept across a reload', async () => {
	await withPlayground(async ({ page }) => {
		assert.deepEqual(await fileNames(page), ['.github/', 'workflows/', 'ci.yml', 'actions/', 'setup/', 'action.yml']);

		await page.locator('#new-file').click();
		const pathEntry = page.locator('.path-entry input');
		await pathEntry.fill('.github/workflows/ci.yml');
		await pathEntry.press('Enter');
		assert.equal(await page.locator('.path-entry .problem').textContent(), 'a file with this path exists');
		assert.equal(await page.locator('.path-entry .help').textContent(), '');
		await pathEntry.fill('/release.yml');
		await pathEntry.press('Enter');
		assert.equal(await page.locator('.path-entry .problem').textContent(), 'the path starts with "/"');
		assert.equal(
			await page.locator('.path-entry .help').textContent(),
			'give a path relative to the repository root',
		);
		await pathEntry.fill('.github/workflows/release.yml');
		await pathEntry.press('Enter');
		assert.deepEqual(await page.locator('#tabs .tab [role="tab"]').allTextContents(), ['ci.yml', 'release.yml']);
		assert.equal(await page.locator('#tabs .tab.active [role="tab"]').textContent(), 'release.yml');

		await page.locator('.monaco-editor textarea, .monaco-editor .native-edit-context').first().focus();
		await page.keyboard.type('on: push\njobs: {}\n');
		await page.waitForFunction(() => document.getElementById('problems-tab').textContent === 'Problems (9)');
		assert.deepEqual(
			await page.locator('#problems .problem-row .place').filter({ hasText: 'release.yml' }).allTextContents(),
			['.github/workflows/release.yml:2:7'],
		);

		await page.getByLabel('Rename .github/workflows/release.yml').click();
		await pathEntry.fill('.github/workflows/publish.yml');
		await pathEntry.press('Enter');
		assert.equal(await page.locator('#tabs .tab.active [role="tab"]').textContent(), 'publish.yml');
		assert.equal(await editorText(page), 'on: push\njobs: {}\n');

		await page.reload();
		await afterTheCheck(page);
		assert.equal(await page.locator('#tabs .tab.active [role="tab"]').textContent(), 'publish.yml');
		assert.equal(await editorText(page), 'on: push\njobs: {}\n');

		await page.getByLabel('Close .github/workflows/publish.yml').click();
		assert.equal(await page.locator('#tabs .tab.active [role="tab"]').textContent(), 'ci.yml');
		await page.getByLabel('Delete .github/workflows/publish.yml').click();
		assert.deepEqual(await fileNames(page), ['.github/', 'workflows/', 'ci.yml', 'actions/', 'setup/', 'action.yml']);
		await page.waitForFunction(() => document.getElementById('problems-tab').textContent === 'Problems (8)');

		await page.getByLabel('Delete actions/setup/action.yml').click();
		await page.locator('#restore-sample').click();
		assert.deepEqual(await fileNames(page), ['.github/', 'workflows/', 'ci.yml', 'actions/', 'setup/', 'action.yml']);
	});
});

const renameWorkflow = await readFile(new URL('./fixtures/browser-rename/rename.yml', import.meta.url), 'utf8');

async function placeTheCursor(page, lineNumber, column) {
	await page.evaluate(([line, character]) => {
		const editor = globalThis.monaco.editor.getEditors()[0];
		editor.setPosition({ lineNumber: line, column: character });
		editor.focus();
	}, [lineNumber, column]);
}

test('F2 renames an environment variable at each use, and a refused rename shows its reason', async () => {
	await withPlayground(async ({ page }) => {
		await page.locator('#new-file').click();
		const pathEntry = page.locator('.path-entry input');
		await pathEntry.fill('.github/workflows/rename.yml');
		await pathEntry.press('Enter');
		await page.evaluate(
			text => globalThis.monaco.editor.getEditors()[0].getModel().setValue(text),
			renameWorkflow,
		);

		await placeTheCursor(page, 8, 8);
		await page.keyboard.press('F2');
		const renameInput = page.locator('.rename-box input');
		await renameInput.waitFor();
		assert.equal(await renameInput.inputValue(), 'GREETING');
		await renameInput.fill('SALUTATION');
		await renameInput.press('Enter');
		await page.waitForFunction(() =>
			globalThis.monaco.editor.getEditors()[0].getModel().getValue().includes('echo "$SALUTATION"')
		);
		assert.equal(await editorText(page), renameWorkflow.replaceAll('GREETING', 'SALUTATION'));

		await placeTheCursor(page, 1, 2);
		await page.keyboard.press('F2');
		await page.locator('.monaco-editor-overlaymessage').filter({ hasText: 'nothing at the cursor can be renamed' })
			.waitFor();
	});
});

test('a hover on a finding names its rule and explains it', async () => {
	await withPlayground(async ({ page }) => {
		await page.locator('#problems .problem-row').first().click();
		await page.evaluate(() => globalThis.monaco.editor.getEditors()[0].trigger('test', 'editor.action.showHover', {}));
		const explanation = page.locator('.monaco-hover').filter({
			hasText: 'Report uses references that name a repository by URL',
		});
		await explanation.first().waitFor();
		assert.ok((await explanation.first().textContent()).includes('vendor-lock-in'));
	});
});

const statusCounts = page => page.locator('#status-counts').textContent();

test('a failed check shows its message in the status bar and the console until a check succeeds', async () => {
	await withPlayground(async ({ page, consoleMessages }) => {
		await page.locator('#new-file').click();
		const pathEntry = page.locator('.path-entry input');
		await pathEntry.fill('.github/actionlint.yaml/inside');
		await pathEntry.press('Enter');
		const failure =
			'the check failed: /workspace/.github/actionlint.yaml: the configuration file is not a regular file';
		await page.waitForFunction(text => document.getElementById('status-counts').textContent === text, failure);
		assert.deepEqual(consoleMessages.filter(([type]) => type === 'error'), [['error', failure]]);

		await page.getByLabel('Delete .github/actionlint.yaml/inside').click();
		await page.waitForFunction(() => document.getElementById('status-counts').textContent.includes('errors'));
		assert.equal(await statusCounts(page), '3 errors, 3 warnings, 2 information');
	});
});

test('a language server that cannot start is named in the status bar', async () => {
	const browser = await chromium.launch({ channel: 'chrome' });
	try {
		const { page } = await openPlayground(browser, { missingPaths: ['pkg/actionlint_rs_bg.wasm'] });
		await page.waitForFunction(() =>
			document.getElementById('status-counts').textContent.startsWith('The language server stopped: ')
		);
	} finally {
		await browser.close();
	}
});
