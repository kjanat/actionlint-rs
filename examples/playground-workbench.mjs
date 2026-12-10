import { noteMarkersByUri, noteText, problemsOf, summaryOf } from './playground-editor-data.mjs';
import {
	createLanguageClient,
	initializeParams,
	markerOf,
	registerLanguageFeatures,
	RETRIEVE_REMOTE_DATA_METHOD,
} from './playground-language-client.mjs';
import { clampedPanelHeight, panelHeightAfterKey, panelHeightLimits } from './playground-panel-layout.mjs';
import { createRetrievedRemoteDataStore } from './playground-remote-retrieval.mjs';
import {
	createWorkspace,
	fileTreeOf,
	languageOfPath,
	problemOfNewPath,
	storedWorkspace,
	withFileCreated,
	withFileDeleted,
	withFileOpened,
	withFileRenamed,
	withPanelCollapsed,
	withPanelHeight,
	withTabClosed,
	withText,
	workspaceFromStored,
} from './playground-workspace.mjs';

const WORKSPACE_STORAGE_KEY = 'actionlint-rs-playground-workspace';
const WORKSPACE_ROOT_URI = 'file:///workspace';
const WORKSPACE_ADDRESS = `${WORKSPACE_ROOT_URI}/`;
const MARKER_OWNER = 'actionlint';
const NOTE_MARKER_OWNER = 'actionlint-analysis-notes';
const CONSOLE_METHOD_OF_MESSAGE_TYPE = new Map([[1, 'error'], [2, 'warn'], [3, 'info'], [4, 'log']]);

const sampleWorkspace = () =>
	createWorkspace([
		{
			path: '.github/workflows/ci.yml',
			text: `on: push
permissions: {}
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: https://github.com/actions/checkout@v4
      - uses: actions/setup-node@v4
        with:
          node_version: 24
      - uses: ./actions/setup
        with:
          version: 1
      - if: startsWith('refs/tags/', github.ref)
        run: echo \${{ github.event.head_commit.message }}
      - run: |
          for file in $(ls *.yml); do
            echo $file
          done
  deploy:
    needs: tests
    runs-on: ubuntu-latest
    steps:
      - run: echo deploy
`,
		},
		{
			path: 'actions/setup/action.yml',
			text: `name: Setup
description: Set up the tools
runs:
  using: composite
  steps:
    - run: echo setup
      shell: bash
`,
		},
	]);

const element = id => document.getElementById(id);
const fileTree = element('file-tree');
const tabs = element('tabs');
const editorPlace = element('editor');
const pathEntryPlace = element('path-entry-place');
const problemsView = element('problems');
const notesView = element('notes');
const problemsTab = element('problems-tab');
const notesTab = element('notes-tab');
const main = element('main');
const panel = element('panel');
const panelResizeHandle = element('panel-resize-handle');
const statusMessage = element('status-message');
const statusProblems = element('status-problems');
const statusNotes = element('status-notes');
const statusLookups = element('status-lookups');
const statusLanguage = element('status-language');
const statusPosition = element('status-position');
const explorerToggle = element('explorer-toggle');
const aboutButton = element('about-button');
const aboutDialog = element('about-dialog');

explorerToggle.addEventListener('click', () => {
	explorerToggle.setAttribute('aria-expanded', String(explorerToggle.getAttribute('aria-expanded') !== 'true'));
});
aboutButton.addEventListener('click', () => aboutDialog.showModal());

function showStatusMessage(text, { busy }) {
	statusMessage.hidden = false;
	statusMessage.classList.toggle('busy', busy);
	statusMessage.querySelector('.label').textContent = text;
}

function created(tag, { attributes = {}, ...properties } = {}, children = []) {
	const node = Object.assign(document.createElement(tag), properties);
	for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, value);
	node.append(...children);
	return node;
}

const SVG_NAMESPACE = 'http://www.w3.org/2000/svg';

function iconOf(name) {
	const icon = document.createElementNS(SVG_NAMESPACE, 'svg');
	icon.setAttribute('class', `icon severity-${name}`);
	icon.setAttribute('aria-hidden', 'true');
	const use = document.createElementNS(SVG_NAMESPACE, 'use');
	use.setAttribute('href', `#icon-${name}`);
	icon.append(use);
	return icon;
}

async function start() {
	let workspace = workspaceFromStored(localStorage.getItem(WORKSPACE_STORAGE_KEY), sampleWorkspace());
	const models = new Map();
	const diagnosticsByUri = new Map();
	let notes = [];
	let shownMessage = null;
	let retrieving = 0;
	let answersAwaitingTheRecheck = 0;
	const store = createRetrievedRemoteDataStore({
		fetch: (url, options) => fetch(url, options),
		now: () => Date.now(),
	});

	const uriOf = path => WORKSPACE_ADDRESS + path.split('/').map(encodeURIComponent).join('/');
	const pathOfUri = uri =>
		uri.startsWith(WORKSPACE_ADDRESS)
			? uri.slice(WORKSPACE_ADDRESS.length).split('/').map(decodeURIComponent).join('/')
			: null;
	const pathOf = model => [...models].find(([, candidate]) => candidate === model)?.[0];
	const modelOfUri = uri => {
		const path = pathOfUri(uri);
		return path === null ? undefined : models.get(path);
	};

	const worker = new Worker(new URL('./playground-language-server-worker.mjs', import.meta.url), { type: 'module' });
	const client = createLanguageClient({
		send: text => worker.postMessage(text),
		onNotification: (method, params) => {
			switch (method) {
				case 'textDocument/publishDiagnostics':
					return showDiagnostics(params);
				case 'actionlint/analysisNotes':
					return showNotes(params.notes);
				case 'window/showMessage':
					return showMessage(params.message);
				case 'window/logMessage':
					return console[CONSOLE_METHOD_OF_MESSAGE_TYPE.get(params.type) ?? 'log'](params.message);
			}
		},
		requestHandlers: {
			[RETRIEVE_REMOTE_DATA_METHOD]: async ({ requests }) => {
				retrieving += requests.length;
				renderStatus();
				try {
					return { retrieved: await store.answer(requests) };
				} finally {
					retrieving -= requests.length;
					answersAwaitingTheRecheck += requests.length;
				}
			},
		},
	});
	worker.addEventListener('message', event => {
		for (const text of event.data) client.receive(text);
	});
	worker.addEventListener('error', event => {
		statusProblems.hidden = true;
		showStatusMessage(`The language server stopped: ${event.message}`, { busy: false });
	});

	const [monaco] = await Promise.all([
		import('./playground-monaco-editor.mjs'),
		client.request('initialize', initializeParams(WORKSPACE_ROOT_URI)),
	]);
	client.notify('initialized', {});

	const darkScheme = matchMedia('(prefers-color-scheme: dark)');
	const themeName = () => darkScheme.matches ? 'vs-dark' : 'vs';

	const editor = monaco.editor.create(editorPlace, {
		model: null,
		theme: themeName(),
		automaticLayout: true,
		fontSize: 13,
		tabSize: 2,
		insertSpaces: true,
		scrollBeyondLastLine: false,
	});
	darkScheme.addEventListener('change', () => monaco.editor.setTheme(themeName()));
	editor.onDidChangeCursorPosition(renderCursorPosition);
	editor.onDidChangeModel(renderCursorPosition);

	registerLanguageFeatures(monaco, client, {
		uriOf: model => {
			const path = pathOf(model);
			return path === undefined ? model.uri.toString() : uriOf(path);
		},
		documentOf: uri => {
			const model = modelOfUri(uri);
			return model === undefined ? undefined : { resource: model.uri, versionId: model.getVersionId() };
		},
	});

	function openDocument(path, text) {
		const model = monaco.editor.createModel(text, languageOfPath(path), monaco.Uri.parse(uriOf(path)));
		model.onDidChangeContent(() => {
			const current = pathOf(model);
			if (current === undefined) return;
			client.notify('textDocument/didChange', {
				textDocument: { uri: uriOf(current), version: model.getVersionId() },
				contentChanges: [{ text: model.getValue() }],
			});
			workspace = withText(workspace, current, model.getValue());
			save();
		});
		models.set(path, model);
		client.notify('textDocument/didOpen', {
			textDocument: { uri: uriOf(path), languageId: languageOfPath(path), version: model.getVersionId(), text },
		});
	}

	function closeDocument(path) {
		const model = models.get(path);
		models.delete(path);
		diagnosticsByUri.delete(uriOf(path));
		client.notify('textDocument/didClose', { textDocument: { uri: uriOf(path) } });
		model.dispose();
	}

	function synchronizeDocuments() {
		for (const path of [...models.keys()]) {
			if (!workspace.files.some(file => file.path === path)) closeDocument(path);
		}
		for (const file of workspace.files) {
			const model = models.get(file.path);
			if (model === undefined) openDocument(file.path, file.text);
			else if (model.getValue() !== file.text) model.setValue(file.text);
		}
	}

	function save() {
		localStorage.setItem(WORKSPACE_STORAGE_KEY, storedWorkspace(workspace));
	}

	function change(next) {
		workspace = next;
		synchronizeDocuments();
		save();
		renderWorkspace();
		renderProblems();
	}

	function reveal(path, range) {
		change(withFileOpened(workspace, path));
		if (workspace.activePath !== path) return;
		editor.setSelection(range);
		editor.revealRangeInCenter(range);
		editor.focus();
	}

	function askForPath(initialPath, accept) {
		const form = element('path-entry-template').content.cloneNode(true).querySelector('form');
		const input = form.querySelector('input');
		const problem = form.querySelector('.problem');
		const problemHelp = form.querySelector('.help');
		const close = () => form.remove();
		input.value = initialPath;
		form.addEventListener('submit', event => {
			event.preventDefault();
			const refused = input.value === initialPath ? null : problemOfNewPath(workspace, input.value);
			if (refused !== null) {
				problem.textContent = refused.statement;
				problemHelp.textContent = refused.help ?? '';
				return;
			}
			close();
			if (input.value !== initialPath) accept(input.value);
		});
		input.addEventListener('keydown', event => {
			if (event.key === 'Escape') close();
		});
		pathEntryPlace.replaceChildren(form);
		input.focus();
		input.setSelectionRange(initialPath.lastIndexOf('/') + 1, initialPath.length);
	}

	function renameFile(from) {
		askForPath(from, to => change(withFileRenamed(workspace, from, to)));
	}

	function treeEntry(entry, depth) {
		const indent = `${8 + depth * 12}px`;
		if (entry.kind === 'folder') {
			return created('li', {}, [
				created('div', { className: 'tree-row folder', style: `padding-left: ${indent}` }, [
					created('span', { className: 'name', textContent: `${entry.name}/` }),
				]),
				created('ul', {}, entry.children.map(child => treeEntry(child, depth + 1))),
			]);
		}
		const open = created('button', { type: 'button', className: 'name', textContent: entry.name, title: entry.path });
		open.addEventListener('click', () => change(withFileOpened(workspace, entry.path)));
		const rename = created('button', {
			type: 'button',
			textContent: 'Rename',
			attributes: { 'aria-label': `Rename ${entry.path}` },
		});
		rename.addEventListener('click', () => renameFile(entry.path));
		const remove = created('button', {
			type: 'button',
			textContent: 'Delete',
			attributes: { 'aria-label': `Delete ${entry.path}` },
		});
		remove.addEventListener('click', () => change(withFileDeleted(workspace, entry.path)));
		return created('li', {}, [
			created('div', {
				className: entry.path === workspace.activePath ? 'tree-row active' : 'tree-row',
				style: `padding-left: ${indent}`,
			}, [open, created('span', { className: 'tree-actions' }, [rename, remove])]),
		]);
	}

	function tabOf(path) {
		const active = path === workspace.activePath;
		const select = created('button', {
			type: 'button',
			role: 'tab',
			attributes: { 'aria-selected': String(active) },
			textContent: path.slice(path.lastIndexOf('/') + 1),
			title: path,
		});
		select.addEventListener('click', () => change(withFileOpened(workspace, path)));
		const close = created('button', {
			type: 'button',
			className: 'close',
			textContent: '×',
			attributes: { 'aria-label': `Close ${path}` },
		});
		close.addEventListener('click', () => change(withTabClosed(workspace, path)));
		return created('div', { className: active ? 'tab active' : 'tab' }, [select, close]);
	}

	function renderWorkspace() {
		fileTree.replaceChildren(
			created('ul', {}, fileTreeOf(workspace.files.map(file => file.path)).map(entry => treeEntry(entry, 0))),
		);
		tabs.replaceChildren(...workspace.openPaths.map(tabOf));
		const active = workspace.activePath;
		editorPlace.classList.toggle('empty', active === null);
		const model = active === null ? null : models.get(active);
		if (editor.getModel() !== model) editor.setModel(model);
		statusLanguage.hidden = model === null;
		statusLanguage.textContent = model === null ? '' : languageNameOf(model.getLanguageId());
	}

	function languageNameOf(id) {
		return monaco.languages.getLanguages().find(language => language.id === id)?.aliases?.[0] ?? id;
	}

	function renderCursorPosition() {
		const position = editor.getModel() === null ? null : editor.getPosition();
		statusPosition.hidden = position === null;
		statusPosition.textContent = position === null ? '' : `Ln ${position.lineNumber}, Col ${position.column}`;
	}

	function problemItem(problem) {
		const row = created('button', { type: 'button', className: 'problem-row' }, [
			created('span', { className: `severity severity-${problem.severity}`, textContent: problem.severity }),
			created('span', { className: 'finding-text' }, [
				created('span', { className: 'message', textContent: problem.message }),
				...(problem.help === null
					? []
					: [created('span', { className: 'help', textContent: `help: ${problem.help}` })]),
			]),
			created('span', { className: 'code', textContent: problem.code }),
			created('span', {
				className: 'place',
				textContent: `${problem.path ?? 'unknown file'}:${problem.line}:${problem.column}`,
			}),
		]);
		row.addEventListener('click', () => {
			if (problem.path !== null) reveal(problem.path, problem.range);
		});
		return created('li', {}, [row]);
	}

	function emptyView(text) {
		return created('li', { className: 'empty-view', textContent: text });
	}

	function renderStatus() {
		const summary = summaryOf(problemsOf(diagnosticsByUri, pathOfUri), notes, retrieving + answersAwaitingTheRecheck);
		if (shownMessage === null) statusMessage.hidden = true;
		else showStatusMessage(shownMessage, { busy: false });
		statusProblems.hidden = shownMessage !== null;
		statusProblems.setAttribute('aria-label', summary.problems.label);
		statusProblems.replaceChildren(
			...summary.problems.counts.map(({ severity, count }) =>
				created('span', { className: 'status-count' }, [iconOf(severity), String(count)])
			),
		);
		statusNotes.hidden = summary.notes === null;
		statusNotes.textContent = summary.notes ?? '';
		statusLookups.hidden = summary.lookups === null;
		statusLookups.querySelector('.label').textContent = summary.lookups ?? '';
	}

	function renderProblems() {
		const problems = problemsOf(diagnosticsByUri, pathOfUri);
		problemsView.replaceChildren(
			...(problems.length === 0 ? [emptyView('No problems have been found.')] : problems.map(problemItem)),
		);
		problemsTab.textContent = `Problems (${problems.length})`;
		renderStatus();
	}

	function showDiagnostics({ uri, diagnostics }) {
		diagnosticsByUri.set(uri, diagnostics);
		const model = modelOfUri(uri);
		if (model !== undefined) {
			monaco.editor.setModelMarkers(
				model,
				MARKER_OWNER,
				diagnostics.map(diagnostic => markerOf(diagnostic, related => modelOfUri(related)?.uri)),
			);
		}
		renderProblems();
	}

	function showNotes(analysisNotes) {
		notes = analysisNotes;
		shownMessage = null;
		answersAwaitingTheRecheck = 0;
		const markers = noteMarkersByUri(notes);
		for (const [path, model] of models) {
			monaco.editor.setModelMarkers(model, NOTE_MARKER_OWNER, markers.get(uriOf(path)) ?? []);
		}
		const items = notes.map(note => created('li', { textContent: noteText(note) }));
		notesView.replaceChildren(...(items.length === 0 ? [emptyView('The analysis is complete.')] : items));
		notesTab.textContent = `Notes (${items.length})`;
		renderProblems();
	}

	function showMessage(message) {
		shownMessage = message;
		answersAwaitingTheRecheck = 0;
		renderStatus();
	}

	function selectPanel(selected) {
		for (const [tab, view] of [[problemsTab, problemsView], [notesTab, notesView]]) {
			tab.setAttribute('aria-selected', String(tab === selected));
			view.hidden = tab !== selected;
		}
	}
	problemsTab.addEventListener('click', () => selectPanel(problemsTab));
	notesTab.addEventListener('click', () => selectPanel(notesTab));

	function showPanelView(tab) {
		selectPanel(tab);
		if (workspace.panel.collapsed) changePanel(withPanelCollapsed(workspace, false));
	}
	statusProblems.addEventListener('click', () => showPanelView(problemsTab));
	statusNotes.addEventListener('click', () => showPanelView(notesTab));

	const heightOfEditorAndPanel = () => main.clientHeight - tabs.offsetHeight - panelResizeHandle.offsetHeight;
	const currentPanelLimits = () => panelHeightLimits(heightOfEditorAndPanel());

	function renderPanel() {
		const limits = currentPanelLimits();
		const { height, collapsed } = workspace.panel;
		main.classList.toggle('panel-collapsed', collapsed);
		if (height === null) main.style.removeProperty('--panel-height');
		else main.style.setProperty('--panel-height', `${clampedPanelHeight(height, limits)}px`);
		panelResizeHandle.setAttribute('aria-valuemin', String(limits.minimum));
		panelResizeHandle.setAttribute('aria-valuemax', String(Math.round(limits.maximum)));
		panelResizeHandle.setAttribute('aria-valuenow', String(Math.round(panel.getBoundingClientRect().height)));
		editor.layout();
	}

	function changePanel(next) {
		workspace = next;
		save();
		renderPanel();
	}

	const toggleCollapsedPanel = () => changePanel(withPanelCollapsed(workspace, !workspace.panel.collapsed));

	const shownPanelHeight = () => panel.getBoundingClientRect().height;

	panelResizeHandle.addEventListener('pointerdown', event => {
		if (event.pointerType === 'mouse' && event.button !== 0) return;
		event.preventDefault();
		panelResizeHandle.setPointerCapture(event.pointerId);
		panelResizeHandle.classList.add('dragging');
		const startY = event.clientY;
		const startHeight = shownPanelHeight();
		const limits = currentPanelLimits();
		const move = moved => {
			workspace = withPanelHeight(workspace, clampedPanelHeight(startHeight + startY - moved.clientY, limits));
			renderPanel();
		};
		const end = () => {
			panelResizeHandle.classList.remove('dragging');
			panelResizeHandle.removeEventListener('pointermove', move);
			save();
		};
		panelResizeHandle.addEventListener('pointermove', move);
		panelResizeHandle.addEventListener('lostpointercapture', end, { once: true });
	});
	panelResizeHandle.addEventListener('dblclick', toggleCollapsedPanel);
	panelResizeHandle.addEventListener('keydown', event => {
		if (event.key === 'Enter') {
			event.preventDefault();
			toggleCollapsedPanel();
			return;
		}
		const height = panelHeightAfterKey(event.key, shownPanelHeight(), currentPanelLimits());
		if (height === null) return;
		event.preventDefault();
		changePanel(withPanelHeight(workspace, height));
	});
	new ResizeObserver(renderPanel).observe(main);

	element('new-file').addEventListener('click', () => {
		askForPath('.github/workflows/', path => change(withFileCreated(workspace, path, '')));
	});
	element('restore-sample').addEventListener('click', () => change({ ...sampleWorkspace(), panel: workspace.panel }));

	synchronizeDocuments();
	renderWorkspace();
	renderPanel();
	renderStatus();
}

start().catch(error => {
	showStatusMessage(`The playground did not start: ${error instanceof Error ? error.message : error}`, {
		busy: false,
	});
});
