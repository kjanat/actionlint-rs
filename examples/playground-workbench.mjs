import init, { lintFiles } from './pkg/actionlint_rs.js';
import {
	markersOf,
	problemsOf,
	quickFixesAt,
	quickFixesForTheCheckedText,
	summaryOf,
} from './playground-editor-data.mjs';
import { createRetrievedRemoteDataStore, lintUntilRemoteDataIsRetrieved } from './playground-remote-retrieval.mjs';
import { filesAndConfiguration, noteText } from './playground-text-edits.mjs';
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
	withTabClosed,
	withText,
	workspaceFromStored,
} from './playground-workspace.mjs';

const MONACO_EDITOR_FILES = 'https://cdn.jsdelivr.net/npm/monaco-editor@0.58.0/min/vs';
const WORKSPACE_STORAGE_KEY = 'actionlint-rs-playground-workspace';
const WORKSPACE_ADDRESS = 'file:///workspace/';
const MARKER_OWNER = 'actionlint';
const MILLISECONDS_OF_QUIET_BEFORE_A_LINT = 200;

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
const statusCounts = element('status-counts');
const statusCompleteness = element('status-completeness');
const statusLookups = element('status-lookups');

function loadMonacoEditor() {
	return new Promise((resolve, reject) => {
		const loader = document.createElement('script');
		loader.src = `${MONACO_EDITOR_FILES}/loader.js`;
		loader.addEventListener('error', () => reject(new Error(`${loader.src} did not load`)));
		loader.addEventListener('load', () => {
			globalThis.require.config({ paths: { vs: MONACO_EDITOR_FILES } });
			globalThis.require(['vs/editor/editor.main'], () => resolve(globalThis.monaco), reject);
		});
		document.head.append(loader);
	});
}

function created(tag, properties = {}, children = []) {
	const node = Object.assign(document.createElement(tag), properties);
	node.append(...children);
	return node;
}

async function start() {
	const [monaco] = await Promise.all([loadMonacoEditor(), init()]);
	let workspace = workspaceFromStored(localStorage.getItem(WORKSPACE_STORAGE_KEY), sampleWorkspace());
	let lastResult = { diagnostics: [], incompleteness: [] };
	let modelVersionsOfTheLastResult = new Map();
	let lintGeneration = 0;
	let pendingLint = 0;
	const models = new Map();
	const store = createRetrievedRemoteDataStore({
		fetch: (url, options) => fetch(url, options),
		now: () => Date.now(),
	});

	const uriOf = path => monaco.Uri.parse(WORKSPACE_ADDRESS + path.split('/').map(encodeURIComponent).join('/'));
	const pathOf = model => [...models].find(([, candidate]) => candidate === model)?.[0];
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

	function modelOf(path) {
		let model = models.get(path);
		if (model === undefined) {
			const text = workspace.files.find(file => file.path === path).text;
			model = monaco.editor.createModel(text, languageOfPath(path), uriOf(path));
			model.onDidChangeContent(() => {
				const current = pathOf(model);
				if (current === undefined) return;
				workspace = withText(workspace, current, model.getValue());
				save();
				scheduleLint();
			});
			models.set(path, model);
		}
		return model;
	}

	function save() {
		localStorage.setItem(WORKSPACE_STORAGE_KEY, storedWorkspace(workspace));
	}

	function change(next) {
		workspace = next;
		for (const [path, model] of [...models]) {
			if (!workspace.files.some(file => file.path === path)) {
				model.dispose();
				models.delete(path);
			}
		}
		save();
		renderWorkspace();
		scheduleLint();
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
		askForPath(from, to => {
			const model = models.get(from);
			models.delete(from);
			model?.dispose();
			change(withFileRenamed(workspace, from, to));
		});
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
		const rename = created('button', { type: 'button', textContent: 'Rename', ariaLabel: `Rename ${entry.path}` });
		rename.addEventListener('click', () => renameFile(entry.path));
		const remove = created('button', { type: 'button', textContent: 'Delete', ariaLabel: `Delete ${entry.path}` });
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
			ariaSelected: String(active),
			textContent: path.slice(path.lastIndexOf('/') + 1),
			title: path,
		});
		select.addEventListener('click', () => change(withFileOpened(workspace, path)));
		const close = created('button', {
			type: 'button',
			className: 'close',
			textContent: '×',
			ariaLabel: `Close ${path}`,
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
		const model = active === null ? null : modelOf(active);
		if (editor.getModel() !== model) editor.setModel(model);
	}

	function problemItem(problem) {
		const row = created('button', { type: 'button', className: 'problem-row' }, [
			created('span', { className: `severity-${problem.severity}`, textContent: problem.severity }),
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

	function show(result, progress, checkedModelVersions) {
		lastResult = result;
		modelVersionsOfTheLastResult = checkedModelVersions;
		for (const file of workspace.files) {
			const markers = markersOf(result.diagnostics, file.path).map(({ relatedLocations, ...marker }) => ({
				...marker,
				relatedInformation: relatedLocations
					.filter(related => workspace.files.some(candidate => candidate.path === related.path))
					.map(({ path, ...related }) => ({ ...related, resource: uriOf(path) })),
			}));
			monaco.editor.setModelMarkers(modelOf(file.path), MARKER_OWNER, markers);
		}
		const problems = problemsOf(result.diagnostics);
		problemsView.replaceChildren(
			...(problems.length === 0 ? [emptyView('No problems have been found.')] : problems.map(problemItem)),
		);
		const notes = result.incompleteness.map(note => created('li', { textContent: noteText(note) }));
		notesView.replaceChildren(...(notes.length === 0 ? [emptyView('The analysis is complete.')] : notes));
		problemsTab.textContent = `Problems (${problems.length})`;
		notesTab.textContent = `Notes (${notes.length})`;
		const summary = summaryOf(result, progress.retrieving);
		statusCounts.textContent =
			`${summary.errors} errors, ${summary.warnings} warnings, ${summary.information} information`;
		statusCompleteness.textContent = summary.completeness;
		statusLookups.textContent = summary.lookups;
	}

	function showFailure(error) {
		statusCounts.textContent = `The check failed: ${error instanceof Error ? error.message : error}`;
		statusCompleteness.textContent = '';
		statusLookups.textContent = '';
	}

	function lint() {
		const generation = lintGeneration += 1;
		const { files, configuration } = filesAndConfiguration(workspace.files);
		const checkedModelVersions = new Map(
			workspace.files.map(file => [file.path, modelOf(file.path).getVersionId()]),
		);
		lintUntilRemoteDataIsRetrieved({
			lint: retrieved => lintFiles(files, configuration, retrieved),
			store,
			onResult: (result, progress) => show(result, progress, checkedModelVersions),
			isSuperseded: () => generation !== lintGeneration,
		}).catch(showFailure);
	}

	function scheduleLint() {
		clearTimeout(pendingLint);
		pendingLint = setTimeout(lint, MILLISECONDS_OF_QUIET_BEFORE_A_LINT);
	}

	monaco.languages.registerCodeActionProvider('*', {
		provideCodeActions(model, range) {
			const path = pathOf(model);
			const holdsTheCheckedText = edited =>
				workspace.files.some(file => file.path === edited)
				&& modelOf(edited).getVersionId() === modelVersionsOfTheLastResult.get(edited);
			const fixes = path === undefined || !holdsTheCheckedText(path)
				? []
				: quickFixesForTheCheckedText(quickFixesAt(lastResult.diagnostics, path, range), holdsTheCheckedText);
			return {
				actions: fixes
					.map(fix => ({
						title: fix.title,
						kind: 'quickfix',
						isPreferred: fix.preferred,
						edit: {
							edits: fix.edits.map(edit => ({
								resource: modelOf(edit.path).uri,
								versionId: modelVersionsOfTheLastResult.get(edit.path),
								textEdit: { range: edit.range, text: edit.text },
							})),
						},
					})),
				dispose() {},
			};
		},
	});

	function selectPanel(selected) {
		for (const [tab, view] of [[problemsTab, problemsView], [notesTab, notesView]]) {
			tab.ariaSelected = String(tab === selected);
			view.hidden = tab !== selected;
		}
	}
	problemsTab.addEventListener('click', () => selectPanel(problemsTab));
	notesTab.addEventListener('click', () => selectPanel(notesTab));

	element('new-file').addEventListener('click', () => {
		askForPath('.github/workflows/', path => change(withFileCreated(workspace, path, '')));
	});
	element('restore-sample').addEventListener('click', () => change(sampleWorkspace()));

	renderWorkspace();
	lint();
}

start().catch(error => {
	statusCounts.textContent = `The playground did not start: ${error instanceof Error ? error.message : error}`;
});
