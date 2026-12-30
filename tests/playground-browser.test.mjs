import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';
import { chromium } from 'playwright-core';
import { summaryOf } from '../examples/playground-editor-data.mjs';
import { EDITOR_MINIMUM_HEIGHT, PANEL_MINIMUM_HEIGHT } from '../examples/playground-panel-layout.mjs';
import { languageOfPath } from '../examples/playground-workspace.mjs';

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
	['js', 'text/javascript; charset=utf-8'],
	['css', 'text/css; charset=utf-8'],
	['svg', 'image/svg+xml'],
	['ttf', 'font/ttf'],
	['wasm', 'application/wasm'],
]);
const LANGUAGE_SERVER_MODULE = /^assets\/actionlint_rs_bg-[\w-]{8}\.wasm$/;

const WIDE_SCREEN = { viewport: { width: 1400, height: 900 } };
const PHONE_SCREEN = { viewport: { width: 360, height: 740 }, isMobile: true, hasTouch: true };

async function openPlayground(browser, { missingFiles = [], screen = WIDE_SCREEN, gitHubAnswers = null } = {}) {
	const context = await browser.newContext(screen);
	const page = await context.newPage();
	const requestsToGitHub = [];
	const requestsElsewhere = [];
	const pageErrors = [];
	const consoleMessages = [];
	page.on('pageerror', error => pageErrors.push(error.message));
	page.on('console', message => consoleMessages.push([message.type(), message.text()]));
	await context.route('**/*', async route => {
		requestsElsewhere.push(route.request().url());
		await route.abort();
	});
	await context.route(`${PLAYGROUND_ORIGIN}/**`, async route => {
		const path = new URL(route.request().url()).pathname.slice(1) || 'index.html';
		if (missingFiles.some(missing => missing.test(path))) return route.fulfill({ status: 404 });
		const body = await readFile(new URL(path, site));
		await route.fulfill({ body, contentType: MEDIA_TYPES.get(path.slice(path.lastIndexOf('.') + 1)) });
	});
	const answerFromGitHub = (body, contentType) => async route => {
		requestsToGitHub.push(route.request().url());
		await gitHubAnswers;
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
	return { page, requestsToGitHub, requestsElsewhere, pageErrors, consoleMessages };
}

const problemCodes = page => page.locator('#problems .problem-row .code').allTextContents();
const fileNames = page => page.locator('#file-tree .tree-row .name').allTextContents();
const editorText = page => page.evaluate(() => globalThis.monaco.editor.getEditors()[0].getModel().getValue());

async function afterTheCheck(page) {
	await page.locator('#problems li').first().waitFor({ state: 'attached' });
	await page.waitForFunction(() =>
		document.getElementById('status-lookups').hidden
		&& !document.getElementById('status-problems').hidden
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

test('the playground checks the sample with a remote action manifest', async () => {
	await withPlayground(async ({ page, requestsToGitHub }) => {
		const shownCodes = await problemCodes(page);
		assert.strictEqual(await problemsTabText(page), `Problems (${shownCodes.length})`);
		assert.deepStrictEqual(
			['job-needs', 'unknown-input'].filter(rule => shownCodes.some(code => code.startsWith(`${rule}/`))),
			['job-needs', 'unknown-input'],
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
			hasText: 'job-needs/needs-unknown-job',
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
		const codesBeforeTheFix = await problemCodes(page);
		await page.locator('#problems .problem-row').first().click();
		const selected = await page.evaluate(() => {
			const editor = globalThis.monaco.editor.getEditors()[0];
			return editor.getModel().getValueInRange(editor.getSelection());
		});
		assert.strictEqual(selected, 'https://github.com/actions/checkout@v4');

		await page.keyboard.press('Control+.');
		await page.getByText('Write "actions/checkout@v4"', { exact: true }).click();
		await untilTheProblemsTabReads(page, `Problems (${rowCountBeforeTheFix - 2})`);
		assert.deepStrictEqual(
			(await editorText(page)).split('\n').filter(line => line.includes('actions/checkout')),
			['      - uses: actions/checkout@v4'],
		);
		const codesAfterTheFix = await problemCodes(page);
		assert.deepStrictEqual(
			codesBeforeTheFix.filter(code => !codesAfterTheFix.includes(code)).toSorted(),
			[
				'vendor-lock-in/repository-url-in-uses',
				'workspace-relative-uses/workspace-path-without-a-known-checkout',
			],
		);
	});
});

test('a missing action appears in Problems and a quick fix corrects its name', async () => {
	await withPlayground(async ({ page, requestsElsewhere }) => {
		const headers = { 'access-control-allow-origin': '*' };
		await page.route(
			'https://api.github.com/repos/actions/checko/commits/{v4,HEAD}',
			route => route.fulfill({ status: 404, headers }),
		);
		const commit = '11d5960a326750d5838078e36cf38b85af677262';
		await page.route(
			'https://api.github.com/repos/actions/checkout/commits/v4',
			route => route.fulfill({ body: commit, contentType: 'application/vnd.github.sha', headers }),
		);
		const manifest = `https://raw.githubusercontent.com/actions/checkout/${commit}/action.yml`;
		await page.route(manifest, route =>
			route.fulfill({
				body: 'name: Checkout\ndescription: Check out a repository\nruns: {using: node24, main: dist/index.js}\n',
				contentType: 'text/plain; charset=utf-8',
				headers,
			}));
		const workflow = `on: push
permissions: {}
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: 'actions/checko@v4'
      - uses: actions/setup-node@v4
`;
		await page.evaluate(text => globalThis.monaco.editor.getEditors()[0].getModel().setValue(text), workflow);
		const problem = page.locator('#problems .problem-row').filter({
			hasText: 'missing-repository-action/repository-action-not-found',
		});
		await problem.click();
		assert.match(await problem.locator('.message').textContent(), /actions\/checko@v4/);
		assert.strictEqual(await page.locator('#notes-tab').textContent(), 'Notes (0)');
		await page.keyboard.press('Control+.');
		const fetched = page.waitForResponse(manifest);
		await page.getByText('Write "actions/checkout@v4"', { exact: true }).click();
		await fetched;
		await afterTheCheck(page);
		assert.strictEqual(await problemsTabText(page), 'Problems (0)');
		assert.strictEqual(await page.locator('#notes-tab').textContent(), 'Notes (0)');
		assert.strictEqual(await editorText(page), workflow.replace('checko@', 'checkout@'));
		assert.deepStrictEqual(requestsElsewhere, []);
	});
});

test('a missing ref has one tag list and a choice that changes only the ref', async () => {
	await withPlayground(async ({ page, requestsElsewhere }) => {
		const headers = { 'access-control-allow-origin': '*' };
		const revisions = 'https://api.github.com/repos/actions/setup-node/commits';
		await page.route(`${revisions}/v8`, route => route.fulfill({
			status: 422,
			headers,
			json: { message: 'No commit found for SHA: v8', status: '422' },
		}));
		const commit = '8fccf151e3ba8038c300f83b40c8fd1e94f9c5ce';
		await page.route(
			`${revisions}/{HEAD,v7}`,
			route => route.fulfill({ body: commit, contentType: 'application/vnd.github.sha', headers }),
		);
		const manifest = `https://raw.githubusercontent.com/actions/setup-node/${commit}/action.yml`;
		await page.route(
			manifest,
			route => route.fulfill({ body: SETUP_NODE_MANIFEST, contentType: 'text/plain; charset=utf-8', headers }),
		);
		const workflow = `on: push
permissions: {}
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: 'actions/setup-node@v8' # Keep this comment.
`;
		await page.evaluate(text => globalThis.monaco.editor.getEditors()[0].getModel().setValue(text), workflow);
		await page.locator('#problems .problem-row').filter({
			hasText: 'missing-repository-action/repository-ref-not-found',
		}).click();
		await page.evaluate(() => globalThis.monaco.editor.getEditors()[0].trigger('test', 'editor.action.showHover', {}));
		const hover = page.locator('.monaco-hover').filter({ hasText: 'The job fails before its first step.' }).first();
		await hover.waitFor();
		const content = await hover.textContent();
		assert.strictEqual(content.match(/GitHub could not find ref "v8" in actions\/setup-node/g)?.length, 1);
		assert.strictEqual(content.match(/Known major tags/g)?.length, 1);
		assert.strictEqual(content.match(/\bv7\b/g)?.length, 1);
		assert.doesNotMatch(content, /rules explain|Use actions\/setup-node@/);
		await page.keyboard.press('Escape');
		await page.keyboard.press('Control+.');
		const fetched = page.waitForResponse(manifest);
		await page.getByText('Use actions/setup-node@v7', { exact: true }).click();
		await fetched;
		await afterTheCheck(page);
		assert.strictEqual(await problemsTabText(page), 'Problems (0)');
		assert.strictEqual(await page.locator('#notes-tab').textContent(), 'Notes (0)');
		assert.strictEqual(await editorText(page), workflow.replace('@v8', '@v7'));
		assert.deepStrictEqual(requestsElsewhere, []);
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

test('F2 renames a job ID at each use, and a refused rename shows its reason', async () => {
	await withPlayground(async ({ page }) => {
		await page.locator('#new-file').click();
		const pathEntry = page.locator('.path-entry input');
		await pathEntry.fill('.github/workflows/rename.yml');
		await pathEntry.press('Enter');
		await page.evaluate(
			text => globalThis.monaco.editor.getEditors()[0].getModel().setValue(text),
			renameWorkflow,
		);

		await placeTheCursorInside(page, renameWorkflow, 'greet');
		await page.keyboard.press('F2');
		const renameInput = page.locator('.rename-box input');
		await renameInput.waitFor();
		assert.strictEqual(await renameInput.inputValue(), 'greet');
		await renameInput.fill('welcome');
		await renameInput.press('Enter');
		await page.waitForFunction(() =>
			globalThis.monaco.editor.getEditors()[0].getModel().getValue().includes('needs: welcome')
		);
		assert.strictEqual(await editorText(page), renameWorkflow.replaceAll('greet', 'welcome'));

		await placeTheCursorInside(page, renameWorkflow.replaceAll('greet', 'welcome'), 'on: push');
		await page.keyboard.press('F2');
		await page.locator('.monaco-editor-overlaymessage').filter({ hasText: 'nothing at the cursor can be renamed' })
			.waitFor();
	});
});

test('a hover adds the execution consequence to the diagnostic', async () => {
	await withPlayground(async ({ page }) => {
		await page.locator('#problems .problem-row').first().click();
		await page.evaluate(() => globalThis.monaco.editor.getEditors()[0].trigger('test', 'editor.action.showHover', {}));
		const explanation = page.locator('.monaco-hover').filter({
			hasText: 'The job fails before its first step.',
		});
		await explanation.first().waitFor();
		assert.strictEqual((await explanation.first().textContent()).match(/vendor-lock-in/g)?.length, 1);
	});
});

const statusItems = page =>
	page.evaluate(() =>
		Object.fromEntries(
			['status-message', 'status-problems', 'status-notes', 'status-lookups', 'status-language', 'status-position']
				.map(id => document.getElementById(id))
				.filter(item => !item.hidden)
				.map(item => [item.id, item.getAttribute('aria-label') ?? item.textContent.trim()]),
		)
	);
const problemsLabel = page => page.locator('#status-problems').getAttribute('aria-label');

test('a failed check shows its message in the status bar and the console until a check succeeds', async () => {
	await withPlayground(async ({ page, consoleMessages }) => {
		const labelBeforeTheFailure = await problemsLabel(page);
		await page.locator('#new-file').click();
		const pathEntry = page.locator('.path-entry input');
		await pathEntry.fill('.github/actionlint.yaml/inside');
		await pathEntry.press('Enter');
		const failure =
			'the check failed: /workspace/.github/actionlint.yaml: the configuration file is not a regular file';
		await page.locator('#status-message').filter({ hasText: failure }).waitFor();
		assert.deepStrictEqual(await statusItems(page), {
			'status-message': failure,
			'status-language': 'Plain Text',
			'status-position': 'Ln 1, Col 1',
		});
		assert.deepStrictEqual(consoleMessages.filter(([type]) => type === 'error'), [['error', failure]]);

		await page.getByLabel('Delete .github/actionlint.yaml/inside').click();
		await page.locator('#status-message').waitFor({ state: 'hidden' });
		await page.waitForFunction(
			label => document.getElementById('status-problems').getAttribute('aria-label') === label,
			labelBeforeTheFailure,
		);
	});
});

test('a language server that cannot start is named in the status bar', async () => {
	const browser = await chromium.launch({ channel: 'chrome' });
	try {
		const { page } = await openPlayground(browser, { missingFiles: [LANGUAGE_SERVER_MODULE] });
		await page.locator('#status-message').filter({ hasText: 'The language server stopped: ' }).waitFor();
		assert.deepStrictEqual(await page.locator('#status-problems').isHidden(), true);
	} finally {
		await browser.close();
	}
});

test('the page requests nothing from an origin other than its own and GitHub', async () => {
	await withPlayground(async ({ requestsElsewhere }) => {
		assert.deepStrictEqual(requestsElsewhere, []);
	});
});

test('every language the workspace assigns to a file is registered in the editor', async () => {
	await withPlayground(async ({ page }) => {
		const registered = await page.evaluate(() =>
			globalThis.monaco.languages.getLanguages().map(language => language.id)
		);
		const paths = [
			'a.yml',
			'a.json',
			'a.toml',
			'a.sh',
			'a.ps1',
			'a.py',
			'a.js',
			'a.ts',
			'a.md',
			'Dockerfile',
			'LICENSE',
		];
		assert.deepStrictEqual(paths.filter(path => !registered.includes(languageOfPath(path))), []);
	});
});

const severityCountsOfTheStatusBar = page =>
	page.locator('#status-problems .status-count').evaluateAll(counts =>
		counts.map(count => [count.querySelector('svg').classList[1], count.textContent])
	);

test('the problems item of the status bar counts the problems of the Problems view by severity', async () => {
	await withPlayground(async ({ page }) => {
		const severities = await page.locator('#problems .problem-row .severity').allTextContents();
		const expected = summaryOf(severities.map(severity => ({ severity })), [], 0).problems;
		assert.deepStrictEqual(
			await severityCountsOfTheStatusBar(page),
			expected.counts.map(({ severity, count }) => [`severity-${severity}`, String(count)]),
		);
		assert.deepStrictEqual(await problemsLabel(page), expected.label);
	});
});

test('a click on the problems item of the status bar shows the Problems tab and restores the panel', async () => {
	await withPlayground(async ({ page }) => {
		await page.locator('#notes-tab').click();
		await page.locator('#panel-resize-handle').dblclick();
		assert.deepStrictEqual(await page.locator('#problems').isHidden(), true);
		await page.locator('#status-problems').click();
		assert.deepStrictEqual(
			[await page.locator('#problems-tab').getAttribute('aria-selected'), await page.locator('#problems').isVisible()],
			['true', true],
		);
	});
});

test('the status bar names the notes only when there are some, and a click shows the Notes tab', async () => {
	await withPlayground(async ({ page }) => {
		assert.deepStrictEqual(await page.locator('#status-notes').isHidden(), true);
		await page.evaluate(
			jobOnARunnerFromAnExpression => {
				const model = globalThis.monaco.editor.getEditors()[0].getModel();
				model.setValue(model.getValue() + jobOnARunnerFromAnExpression);
			},
			`  build:
    runs-on: \${{ vars.RUNNER }}
    steps:
      - run: ./build.sh
`,
		);
		await page.locator('#status-notes').waitFor();
		const noteCount = await page.locator('#notes li:not(.empty-view)').count();
		assert.deepStrictEqual(await page.locator('#status-notes').textContent(), summaryOf([], Array(noteCount), 0).notes);
		await page.locator('#status-notes').click();
		assert.deepStrictEqual(
			[await page.locator('#notes-tab').getAttribute('aria-selected'), await page.locator('#notes').isVisible()],
			['true', true],
		);
	});
});

test('the status bar shows a spinner item while remote lookups run', async () => {
	const browser = await chromium.launch({ channel: 'chrome' });
	try {
		const gitHub = Promise.withResolvers();
		const { page } = await openPlayground(browser, { gitHubAnswers: gitHub.promise });
		await page.locator('#status-lookups').waitFor();
		assert.deepStrictEqual(
			await page.locator('#status-lookups').evaluate(item => ({
				text: item.textContent.trim(),
				spinnerVisible: item.querySelector('.spinner').checkVisibility(),
			})),
			{ text: summaryOf([], [], 1).lookups, spinnerVisible: true },
		);
		gitHub.resolve();
		await page.locator('#status-lookups').waitFor({ state: 'hidden' });
	} finally {
		await browser.close();
	}
});

test('a superseded lookup cannot leave the playground busy', async () => {
	const browser = await chromium.launch({ channel: 'chrome' });
	try {
		const gitHub = Promise.withResolvers();
		const { page } = await openPlayground(browser, { gitHubAnswers: gitHub.promise });
		await page.locator('#status-lookups').waitFor();
		await page.evaluate(() => {
			const model = globalThis.monaco.editor.getEditors()[0].getModel();
			model.setValue('on: push\npermissions: {}\njobs: {test: {runs-on: ubuntu-latest, steps: [{run: echo ok}]}}\n');
		});
		await afterTheCheck(page);
		const response = page.waitForResponse('https://api.github.com/repos/actions/setup-node/commits/v4');
		gitHub.resolve();
		await response;
		await afterTheCheck(page);
	} finally {
		await browser.close();
	}
});

test('the playground settles after a comment edit with unchanged findings and notes', async () => {
	await withPlayground(async ({ page }) => {
		await page.evaluate(() => {
			const status = document.getElementById('status-lookups');
			const observer = new MutationObserver(() => {
				if (!status.hidden) {
					observer.disconnect();
					status.dataset.sawLookup = 'true';
				}
			});
			observer.observe(status, { attributes: true, attributeFilter: ['hidden'] });
			const model = globalThis.monaco.editor.getEditors()[0].getModel();
			model.setValue(`${model.getValue()}# unrelated\n`);
		});
		await page.locator('#status-lookups[data-saw-lookup]').waitFor({ state: 'attached', timeout: 5000 });
		await afterTheCheck(page);
	});
});

test('the status bar names the language of the active file and the position of the cursor', async () => {
	await withPlayground(async ({ page }) => {
		await page.evaluate(() => globalThis.monaco.editor.getEditors()[0].setPosition({ lineNumber: 3, column: 5 }));
		assert.deepStrictEqual(await statusItems(page), {
			'status-problems': await problemsLabel(page),
			'status-language': 'YAML',
			'status-position': 'Ln 3, Col 5',
		});
		await page.getByLabel('Close .github/workflows/ci.yml').click();
		assert.deepStrictEqual(await statusItems(page), { 'status-problems': await problemsLabel(page) });
	});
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

const aboutDialogEntries = page =>
	page.locator('#about-dialog dt').evaluateAll(terms =>
		terms.map(term => ({
			name: term.textContent.trim(),
			address: term.querySelector('a').getAttribute('href'),
			licence: term.nextElementSibling.querySelector('a').textContent,
			licenceAddress: term.nextElementSibling.querySelector('a').getAttribute('href'),
		}))
	);

test('the About dialog opens from the title bar by keyboard and names each program with its licence', async () => {
	await withPlayground(async ({ page }) => {
		assert.deepStrictEqual(await page.locator('#about-dialog').isHidden(), true);
		await page.locator('#about-button').focus();
		await page.keyboard.press('Enter');
		await page.locator('#about-dialog').waitFor();
		assert.deepStrictEqual(await aboutDialogEntries(page), [
			{
				name: 'actionlint-rs',
				address: 'https://github.com/kjanat/actionlint-rs',
				licence: 'MIT License',
				licenceAddress: 'https://github.com/kjanat/actionlint-rs/blob/master/LICENSE',
			},
			{
				name: 'Monaco Editor',
				address: 'https://github.com/microsoft/monaco-editor',
				licence: 'MIT License',
				licenceAddress: 'https://github.com/microsoft/monaco-editor/blob/main/LICENSE.txt',
			},
			{
				name: 'actionlint mark',
				address: 'https://github.com/kjanat/actionlint',
				licence: 'CC BY 4.0',
				licenceAddress: 'https://creativecommons.org/licenses/by/4.0/',
			},
		]);
		await page.keyboard.press('Escape');
		await page.locator('#about-dialog').waitFor({ state: 'hidden' });
		assert.deepStrictEqual(await page.evaluate(() => document.activeElement.id), 'about-button');
	});
});

test('the status bar holds no licence notice', async () => {
	await withPlayground(async ({ page }) => {
		assert.deepStrictEqual(await page.locator('#status-bar a').count(), 0);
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
					'#about-button, #explorer-toggle, #new-file, #restore-sample, #file-tree button, #tabs button, #panel-tabs button, #problems .problem-row, #status-bar button:not([hidden])',
				),
			]
				.map(target => [target.getAttribute('aria-label') ?? target.textContent, target.getBoundingClientRect().height])
				.filter(([, height]) => height < 40)
		);
		assert.deepStrictEqual(lowTouchTargets, []);
	}, PHONE_SCREEN);
});

const panelLayout = page =>
	page.evaluate(() => {
		const handle = document.getElementById('panel-resize-handle');
		const editor = globalThis.monaco.editor.getEditors()[0];
		return {
			panelHeight: document.getElementById('panel').getBoundingClientRect().height,
			editorHeight: document.getElementById('editor').getBoundingClientRect().height,
			editorLayoutHeight: editor.getLayoutInfo().height,
			editorClientHeight: document.getElementById('editor').clientHeight,
			valueNow: Number(handle.getAttribute('aria-valuenow')),
			valueMinimum: Number(handle.getAttribute('aria-valuemin')),
		};
	});

async function dragThePanelBorderWithTheMouse(page, distanceUp) {
	const handle = await page.locator('#panel-resize-handle').boundingBox();
	const x = handle.x + handle.width / 2;
	const y = Math.round(handle.y + handle.height / 2);
	await page.mouse.move(x, y);
	await page.mouse.down();
	await page.mouse.move(x, y - distanceUp, { steps: 5 });
	await page.mouse.up();
}

async function dragThePanelBorderWithAFinger(page, distanceUp) {
	const handle = await page.locator('#panel-resize-handle').boundingBox();
	const x = handle.x + handle.width / 2;
	const y = Math.round(handle.y + handle.height / 2);
	const session = await page.context().newCDPSession(page);
	const touch = (type, touchY) =>
		session.send('Input.dispatchTouchEvent', { type, touchPoints: type === 'touchEnd' ? [] : [{ x, y: touchY }] });
	await touch('touchStart', y);
	for (let step = 1; step <= 5; step += 1) await touch('touchMove', y - (distanceUp * step) / 5);
	await touch('touchEnd', y - distanceUp);
	await session.detach();
}

const settledLayout = async page => {
	await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
	return panelLayout(page);
};

test('dragging the border between editor and panel with the mouse changes the panel height by the distance', async () => {
	await withPlayground(async ({ page }) => {
		const before = await settledLayout(page);
		await dragThePanelBorderWithTheMouse(page, 60);
		const after = await settledLayout(page);
		assert.deepStrictEqual(
			{
				panelGrowth: after.panelHeight - before.panelHeight,
				editorGrowth: after.editorHeight - before.editorHeight,
				valueNow: after.valueNow,
				editorLayoutHeight: after.editorLayoutHeight,
			},
			{
				panelGrowth: 60,
				editorGrowth: -60,
				valueNow: Math.round(after.panelHeight),
				editorLayoutHeight: after.editorClientHeight,
			},
		);
	});
});

test('on a phone dragging the border with a finger changes the panel height by the distance', async () => {
	await withPlayground(async ({ page }) => {
		const before = await settledLayout(page);
		await dragThePanelBorderWithAFinger(page, -50);
		const after = await settledLayout(page);
		assert.deepStrictEqual(after.panelHeight - before.panelHeight, -50);
	}, PHONE_SCREEN);
});

test('on a phone the border handle is 24 pixels high with a grip', async () => {
	await withPlayground(async ({ page }) => {
		assert.deepStrictEqual(
			await page.locator('#panel-resize-handle').evaluate(handle => {
				const grip = getComputedStyle(handle, '::before');
				return {
					height: handle.getBoundingClientRect().height,
					touchAction: getComputedStyle(handle).touchAction,
					grip: [grip.width, grip.height],
				};
			}),
			{ height: 24, touchAction: 'none', grip: ['40px', '4px'] },
		);
	}, PHONE_SCREEN);
});

test('the arrow keys on the border handle move it by 10 pixels, and Home and End move it to the limits', async () => {
	await withPlayground(async ({ page }) => {
		const before = await settledLayout(page);
		await page.locator('#panel-resize-handle').focus();
		await page.keyboard.press('ArrowUp');
		const raised = await settledLayout(page);
		await page.keyboard.press('ArrowDown');
		await page.keyboard.press('ArrowDown');
		const lowered = await settledLayout(page);
		await page.keyboard.press('Home');
		const lowest = await settledLayout(page);
		await page.keyboard.press('End');
		const highest = await settledLayout(page);
		assert.deepStrictEqual(
			{
				raised: raised.panelHeight - before.panelHeight,
				lowered: lowered.panelHeight - before.panelHeight,
				lowest: [lowest.panelHeight, lowest.valueNow, lowest.valueMinimum],
				editorAtTheHighest: highest.editorHeight,
			},
			{
				raised: 10,
				lowered: -10,
				lowest: [PANEL_MINIMUM_HEIGHT, PANEL_MINIMUM_HEIGHT, PANEL_MINIMUM_HEIGHT],
				editorAtTheHighest: EDITOR_MINIMUM_HEIGHT,
			},
		);
	});
});

test('dragging the border beyond a limit keeps the minimum height of the panel and of the editor', async () => {
	await withPlayground(async ({ page }) => {
		await dragThePanelBorderWithTheMouse(page, -2000);
		const lowest = await settledLayout(page);
		await dragThePanelBorderWithTheMouse(page, 2000);
		const highest = await settledLayout(page);
		assert.deepStrictEqual([lowest.panelHeight, highest.editorHeight], [PANEL_MINIMUM_HEIGHT, EDITOR_MINIMUM_HEIGHT]);
	});
});

test('the panel height survives a reload', async () => {
	await withPlayground(async ({ page }) => {
		await dragThePanelBorderWithTheMouse(page, 80);
		const dragged = await settledLayout(page);
		await page.reload();
		await afterTheCheck(page);
		assert.deepStrictEqual((await settledLayout(page)).panelHeight, dragged.panelHeight);
	});
});

const panelViewShown = page =>
	page.evaluate(() => ({
		height: document.getElementById('panel').getBoundingClientRect().height,
		problemsVisible: document.getElementById('problems').checkVisibility(),
	}));

test('Enter or a double click on the border handle collapses the panel to its tabs and restores it', async () => {
	await withPlayground(async ({ page }) => {
		const restored = await panelViewShown(page);
		const handle = page.locator('#panel-resize-handle');
		await handle.focus();
		await page.keyboard.press('Enter');
		const collapsed = await panelViewShown(page);
		await page.keyboard.press('Enter');
		const restoredByKey = await panelViewShown(page);
		await handle.dblclick();
		const collapsedByMouse = await panelViewShown(page);
		await page.reload();
		await afterTheCheck(page);
		const collapsedAfterAReload = await panelViewShown(page);
		await page.locator('#panel-resize-handle').dblclick();
		const tabStripHeight = await page.locator('#panel-tabs').evaluate(tabs => tabs.getBoundingClientRect().height);
		assert.deepStrictEqual(
			[collapsed, restoredByKey, collapsedByMouse, collapsedAfterAReload, await panelViewShown(page)],
			[
				{ height: tabStripHeight + 1, problemsVisible: false },
				restored,
				{ height: tabStripHeight + 1, problemsVisible: false },
				{ height: tabStripHeight + 1, problemsVisible: false },
				restored,
			],
		);
	});
});

const spinnerAnimation = page =>
	page.locator('#status-lookups .spinner').evaluate(spinner => getComputedStyle(spinner).animationName);

test('the spinner turns, and stands still when the reader asks for reduced motion', async () => {
	await withPlayground(async ({ page }) => {
		assert.deepStrictEqual(await spinnerAnimation(page), 'spin');
	});
	await withPlayground(async ({ page }) => {
		assert.deepStrictEqual(await spinnerAnimation(page), 'none');
	}, { ...WIDE_SCREEN, reducedMotion: 'reduce' });
});

test('a control focused by keyboard shows a focus ring', async () => {
	await withPlayground(async ({ page }) => {
		const rings = [];
		for (const id of ['about-button', 'new-file', 'problems-tab', 'panel-resize-handle', 'status-problems']) {
			await page.locator(`#${id}`).focus();
			rings.push(
				await page.locator(`#${id}`).evaluate(control => {
					const style = getComputedStyle(control);
					return [control.id, style.outlineStyle, style.outlineWidth];
				}),
			);
		}
		assert.deepStrictEqual(rings, [
			['about-button', 'solid', '1px'],
			['new-file', 'solid', '1px'],
			['problems-tab', 'solid', '1px'],
			['panel-resize-handle', 'solid', '1px'],
			['status-problems', 'solid', '1px'],
		]);
	});
});
