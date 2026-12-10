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

const WIDE_SCREEN = { viewport: { width: 1400, height: 900 } };
const PHONE_SCREEN = { viewport: { width: 360, height: 740 }, isMobile: true, hasTouch: true };

async function openPlayground(browser, { missingPaths = [], screen = WIDE_SCREEN } = {}) {
	const context = await browser.newContext(screen);
	const page = await context.newPage();
	const requestsToGitHub = [];
	const pageErrors = [];
	const consoleMessages = [];
	page.on('pageerror', error => pageErrors.push(error.message));
	page.on('console', message => consoleMessages.push([message.type(), message.text()]));
	await context.route(`${PLAYGROUND_ORIGIN}/**`, async route => {
		const path = new URL(route.request().url()).pathname.slice(1) || 'index.html';
		if (missingPaths.some(missing => path.endsWith(missing))) return route.fulfill({ status: 404 });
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

async function withPlayground(run, screen = WIDE_SCREEN) {
	const browser = await chromium.launch({ channel: 'chrome' });
	try {
		const opened = await openPlayground(browser, { screen });
		await afterTheCheck(opened.page);
		await run(opened);
		assert.deepStrictEqual(opened.pageErrors, []);
	} finally {
		await browser.close();
	}
}

const problemRowCount = page => page.locator('#problems .problem-row').count();
const problemsTabText = page => page.locator('#problems-tab').textContent();

async function untilTheProblemsTabReads(page, expected) {
	await page.waitForFunction(text => document.getElementById('problems-tab').textContent === text, expected);
}

test('the playground checks the sample with ShellCheck and a remote action manifest', async () => {
	await withPlayground(async ({ page, requestsToGitHub }) => {
		const shownCodes = await problemCodes(page);
		assert.strictEqual(await problemsTabText(page), `Problems (${shownCodes.length})`);
		assert.deepStrictEqual(
			['shellcheck', 'unknown-input'].filter(rule => shownCodes.some(code => code.startsWith(`${rule}/`))),
			['shellcheck', 'unknown-input'],
		);
		assert.deepStrictEqual(requestsToGitHub, [
			'https://api.github.com/repos/actions/setup-node/commits/v4',
			`https://raw.githubusercontent.com/actions/setup-node/${SETUP_NODE_COMMIT}/action.yml`,
		]);

		const markers = await page.evaluate(() =>
			globalThis.monaco.editor.getModelMarkers({ owner: 'actionlint' }).map(marker => ({
				code: marker.code,
				message: marker.message,
			}))
		);
		assert.deepStrictEqual(markers.map(marker => marker.code).toSorted(), shownCodes.toSorted());

		const firstProblem = page.locator('#problems .problem-row').first();
		const codeOfTheFirstProblem = await firstProblem.locator('.code').textContent();
		assert.deepStrictEqual(
			markers.filter(marker => marker.code === codeOfTheFirstProblem).map(marker => marker.message),
			[[
				await firstProblem.locator('.message').textContent(),
				...await firstProblem.locator('.help').allTextContents(),
			].join('\n\n')],
		);
		const problemWithoutHelp = page.locator('#problems .problem-row').filter({
			hasText: 'shellcheck/shellcheck-error',
		});
		assert.deepStrictEqual(
			[await problemWithoutHelp.count(), await problemWithoutHelp.locator('.help').count()],
			[1, 0],
		);

		await page.locator('#notes-tab').click();
		const noteCount = await page.locator('#notes li:not(.empty-view)').count();
		assert.strictEqual(await page.locator('#notes-tab').textContent(), `Notes (${noteCount})`);
		assert.strictEqual(await page.locator('#problems').isHidden(), true);
	});
});

test('a click on a problem selects its text, and a quick fix rewrites the file', async () => {
	await withPlayground(async ({ page }) => {
		const rowCountBeforeTheFix = await problemRowCount(page);
		await page.locator('#problems .problem-row').first().click();
		const selected = await page.evaluate(() => {
			const editor = globalThis.monaco.editor.getEditors()[0];
			return editor.getModel().getValueInRange(editor.getSelection());
		});
		assert.strictEqual(selected, 'https://github.com/actions/checkout@v4');

		await page.keyboard.press('Control+.');
		await page.getByText('Write "actions/checkout@v4"', { exact: true }).click();
		await untilTheProblemsTabReads(page, `Problems (${rowCountBeforeTheFix - 1})`);
		assert.strictEqual(await problemRowCount(page), rowCountBeforeTheFix - 1);
		assert.deepStrictEqual(
			(await editorText(page)).split('\n').filter(line => line.includes('actions/checkout')),
			['      - uses: actions/checkout@v4'],
		);
		assert.deepStrictEqual(
			(await problemCodes(page)).filter(code => code === 'vendor-lock-in/repository-url-in-uses'),
			[],
		);
	});
});

test('a configuration file created in the playground disables its rule', async () => {
	await withPlayground(async ({ page }) => {
		const codesBefore = await problemCodes(page);
		await page.locator('#new-file').click();
		const pathEntry = page.locator('.path-entry input');
		await pathEntry.fill('.github/actionlint.yaml');
		await pathEntry.press('Enter');
		await page.evaluate(
			text => globalThis.monaco.editor.getEditors()[0].getModel().setValue(text),
			`lint:
  rules:
    disable: [vendor-lock-in]
`,
		);
		await untilTheProblemsTabReads(page, `Problems (${codesBefore.length - 1})`);
		assert.deepStrictEqual(
			await problemCodes(page),
			codesBefore.filter(code => code !== 'vendor-lock-in/repository-url-in-uses'),
		);
	});
});

test('files are created, renamed, deleted and kept across a reload', async () => {
	await withPlayground(async ({ page }) => {
		assert.deepStrictEqual(await fileNames(page), [
			'.github/',
			'workflows/',
			'ci.yml',
			'actions/',
			'setup/',
			'action.yml',
		]);
		const rowCountOfTheSample = await problemRowCount(page);

		await page.locator('#new-file').click();
		const pathEntry = page.locator('.path-entry input');
		await pathEntry.fill('.github/workflows/ci.yml');
		await pathEntry.press('Enter');
		assert.strictEqual(await page.locator('.path-entry .problem').textContent(), 'a file with this path exists');
		assert.strictEqual(await page.locator('.path-entry .help').textContent(), '');
		await pathEntry.fill('/release.yml');
		await pathEntry.press('Enter');
		assert.strictEqual(await page.locator('.path-entry .problem').textContent(), 'the path starts with "/"');
		assert.strictEqual(
			await page.locator('.path-entry .help').textContent(),
			'give a path relative to the repository root',
		);
		await pathEntry.fill('.github/workflows/release.yml');
		await pathEntry.press('Enter');
		assert.deepStrictEqual(await page.locator('#tabs .tab [role="tab"]').allTextContents(), ['ci.yml', 'release.yml']);
		assert.strictEqual(await page.locator('#tabs .tab.active [role="tab"]').textContent(), 'release.yml');

		await page.locator('.monaco-editor textarea, .monaco-editor .native-edit-context').first().focus();
		await page.keyboard.type('on: push\njobs: {}\n');
		await untilTheProblemsTabReads(page, `Problems (${rowCountOfTheSample + 1})`);
		const placesInTheNewFile = page.locator('#problems .problem-row .place').filter({ hasText: 'release.yml' });
		assert.deepStrictEqual(
			(await placesInTheNewFile.allTextContents()).map(place => place.split(':')[0]),
			['.github/workflows/release.yml'],
		);

		await page.getByLabel('Rename .github/workflows/release.yml').click();
		await pathEntry.fill('.github/workflows/publish.yml');
		await pathEntry.press('Enter');
		assert.strictEqual(await page.locator('#tabs .tab.active [role="tab"]').textContent(), 'publish.yml');
		assert.strictEqual(await editorText(page), 'on: push\njobs: {}\n');

		await page.reload();
		await afterTheCheck(page);
		assert.strictEqual(await page.locator('#tabs .tab.active [role="tab"]').textContent(), 'publish.yml');
		assert.strictEqual(await editorText(page), 'on: push\njobs: {}\n');

		await page.getByLabel('Close .github/workflows/publish.yml').click();
		assert.strictEqual(await page.locator('#tabs .tab.active [role="tab"]').textContent(), 'ci.yml');
		await page.getByLabel('Delete .github/workflows/publish.yml').click();
		assert.deepStrictEqual(await fileNames(page), [
			'.github/',
			'workflows/',
			'ci.yml',
			'actions/',
			'setup/',
			'action.yml',
		]);
		await untilTheProblemsTabReads(page, `Problems (${rowCountOfTheSample})`);

		await page.getByLabel('Delete actions/setup/action.yml').click();
		await page.locator('#restore-sample').click();
		assert.deepStrictEqual(await fileNames(page), [
			'.github/',
			'workflows/',
			'ci.yml',
			'actions/',
			'setup/',
			'action.yml',
		]);
	});
});

const renameWorkflow = await readFile(new URL('./fixtures/browser-rename/rename.yml', import.meta.url), 'utf8');

async function placeTheCursorInside(page, text, searched) {
	const before = text.slice(0, text.indexOf(searched));
	const position = {
		lineNumber: before.split('\n').length,
		column: before.length - before.lastIndexOf('\n') + 1,
	};
	await page.evaluate(place => {
		const editor = globalThis.monaco.editor.getEditors()[0];
		editor.setPosition(place);
		editor.focus();
	}, position);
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

		await placeTheCursorInside(page, renameWorkflow, 'GREETING');
		await page.keyboard.press('F2');
		const renameInput = page.locator('.rename-box input');
		await renameInput.waitFor();
		assert.strictEqual(await renameInput.inputValue(), 'GREETING');
		await renameInput.fill('SALUTATION');
		await renameInput.press('Enter');
		await page.waitForFunction(() =>
			globalThis.monaco.editor.getEditors()[0].getModel().getValue().includes('echo "$SALUTATION"')
		);
		assert.strictEqual(await editorText(page), renameWorkflow.replaceAll('GREETING', 'SALUTATION'));

		await placeTheCursorInside(page, renameWorkflow.replaceAll('GREETING', 'SALUTATION'), 'on: push');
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
		const countsBeforeTheFailure = await statusCounts(page);
		await page.locator('#new-file').click();
		const pathEntry = page.locator('.path-entry input');
		await pathEntry.fill('.github/actionlint.yaml/inside');
		await pathEntry.press('Enter');
		const failure =
			'the check failed: /workspace/.github/actionlint.yaml: the configuration file is not a regular file';
		await page.waitForFunction(text => document.getElementById('status-counts').textContent === text, failure);
		assert.deepStrictEqual(consoleMessages.filter(([type]) => type === 'error'), [['error', failure]]);

		await page.getByLabel('Delete .github/actionlint.yaml/inside').click();
		await page.waitForFunction(text => document.getElementById('status-counts').textContent !== text, failure);
		await page.waitForFunction(
			text => document.getElementById('status-counts').textContent === text,
			countsBeforeTheFailure,
		);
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

test('on a phone the page is as wide as the screen', async () => {
	await withPlayground(async ({ page }) => {
		const widths = await page.evaluate(() => ({
			scrollWidth: document.documentElement.scrollWidth,
			clientWidth: document.documentElement.clientWidth,
		}));
		assert.deepStrictEqual(widths, { scrollWidth: 360, clientWidth: 360 });
	}, PHONE_SCREEN);
});

test('on a phone the status bar holds its texts at the bottom of the screen and leaves the panel uncovered', async () => {
	await withPlayground(async ({ page }) => {
		const statusBarPlace = await page.evaluate(() => {
			const statusBar = document.getElementById('status-bar');
			const status = statusBar.getBoundingClientRect();
			const panel = document.getElementById('panel').getBoundingClientRect();
			const sharedWidth = Math.max(0, Math.min(status.right, panel.right) - Math.max(status.left, panel.left));
			const sharedHeight = Math.max(0, Math.min(status.bottom, panel.bottom) - Math.max(status.top, panel.top));
			return {
				statusBarBottom: status.bottom,
				statusBarContentBeyondItsBox: statusBar.scrollHeight - statusBar.clientHeight,
				areaSharedWithThePanel: sharedWidth * sharedHeight,
			};
		});
		assert.deepStrictEqual(statusBarPlace, {
			statusBarBottom: 740,
			statusBarContentBeyondItsBox: 0,
			areaSharedWithThePanel: 0,
		});
	}, PHONE_SCREEN);
});

const explorerState = async page => ({
	toggleVisible: await page.locator('#explorer-toggle').isVisible(),
	expanded: await page.locator('#explorer-toggle').getAttribute('aria-expanded'),
	fileTreeVisible: await page.locator('#file-tree').isVisible(),
});

test('on a phone the explorer starts collapsed and its button opens and closes it', async () => {
	await withPlayground(async ({ page }) => {
		assert.deepStrictEqual(await explorerState(page), {
			toggleVisible: true,
			expanded: 'false',
			fileTreeVisible: false,
		});
		await page.locator('#explorer-toggle').click();
		assert.deepStrictEqual(await explorerState(page), {
			toggleVisible: true,
			expanded: 'true',
			fileTreeVisible: true,
		});
		await page.locator('#explorer-toggle').click();
		assert.deepStrictEqual(await explorerState(page), {
			toggleVisible: true,
			expanded: 'false',
			fileTreeVisible: false,
		});
	}, PHONE_SCREEN);
});

test('on a wide screen the explorer shows its files without a toggle', async () => {
	await withPlayground(async ({ page }) => {
		assert.deepStrictEqual(await explorerState(page), {
			toggleVisible: false,
			expanded: 'false',
			fileTreeVisible: true,
		});
	});
});

const shellScriptLicense = async page => ({
	notice: await page.locator('#shell-script-license').innerText(),
	linkText: await page.locator('#shell-script-license a').innerText(),
	linkTarget: await page.locator('#shell-script-license a').getAttribute('href'),
	linkVisible: await page.locator('#shell-script-license a').isVisible(),
});

test('on a phone the status bar names rshellcheck-core and its licence with a link', async () => {
	await withPlayground(async ({ page }) => {
		assert.deepStrictEqual(await shellScriptLicense(page), {
			notice: 'rshellcheck-core, licensed GPL-3.0-or-later',
			linkText: 'rshellcheck-core',
			linkTarget: 'https://github.com/kjanat/shellcheck-rs',
			linkVisible: true,
		});
	}, PHONE_SCREEN);
});

test('on a wide screen the status bar says that rshellcheck-core checks shell scripts', async () => {
	await withPlayground(async ({ page }) => {
		assert.deepStrictEqual(await shellScriptLicense(page), {
			notice: 'Shell scripts are checked by rshellcheck-core, licensed GPL-3.0-or-later',
			linkText: 'rshellcheck-core',
			linkTarget: 'https://github.com/kjanat/shellcheck-rs',
			linkVisible: true,
		});
	});
});

test('on a phone a problem row shows its severity and rule id on one line above its statement', async () => {
	await withPlayground(async ({ page }) => {
		assert.notStrictEqual(await problemRowCount(page), 0);
		const misplacedParts = await page.evaluate(() =>
			[...document.querySelectorAll('#problems .problem-row')].flatMap(row => {
				const box = selector => row.querySelector(selector).getBoundingClientRect();
				const severity = box('.severity');
				const code = box('.code');
				const message = box('.message');
				const misplaced = [
					code.top === severity.top ? null : 'the rule id stands beside the severity',
					message.top >= Math.max(severity.bottom, code.bottom) ? null : 'the statement stands below them',
					code.right <= document.documentElement.clientWidth ? null : 'the rule id ends on the screen',
				].filter(expectation => expectation !== null);
				return misplaced.length === 0 ? [] : [[row.querySelector('.code').textContent, misplaced]];
			})
		);
		assert.deepStrictEqual(misplacedParts, []);
	}, PHONE_SCREEN);
});

test('on a phone every touch target is at least 40 pixels high', async () => {
	await withPlayground(async ({ page }) => {
		await page.locator('#explorer-toggle').click();
		const lowTouchTargets = await page.evaluate(() =>
			[
				...document.querySelectorAll(
					'#explorer-toggle, #new-file, #restore-sample, #file-tree button, #tabs button, #panel-tabs button, #problems .problem-row',
				),
			]
				.map(target => [target.ariaLabel ?? target.textContent, target.getBoundingClientRect().height])
				.filter(([, height]) => height < 40)
		);
		assert.deepStrictEqual(lowTouchTargets, []);
	}, PHONE_SCREEN);
});
