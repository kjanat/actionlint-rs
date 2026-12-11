import assert from 'node:assert/strict';
import test from 'node:test';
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
} from '../examples/playground-workspace.mjs';

const workflow = { path: '.github/workflows/ci.yml', text: 'on: push\n' };
const action = { path: 'actions/setup/action.yml', text: 'name: Setup\n' };
const workspace = createWorkspace([workflow, action]);

test('a path names the editor language of its file', () => {
	assert.equal(languageOfPath('.github/workflows/ci.yml'), 'yaml');
	assert.equal(languageOfPath('action.YAML'), 'yaml');
	assert.equal(languageOfPath('.github/actionlint.jsonc'), 'json');
	assert.equal(languageOfPath('.github/actionlint.toml'), 'ini');
	assert.equal(languageOfPath('scripts/build.sh'), 'shell');
	assert.equal(languageOfPath('actions/image/Dockerfile'), 'dockerfile');
	assert.equal(languageOfPath('Dockerfile.release'), 'dockerfile');
	assert.equal(languageOfPath('LICENSE'), 'plaintext');
	assert.equal(languageOfPath('notes.unknown'), 'plaintext');
});

test('a new workspace opens its first file', () => {
	assert.deepEqual(workspace.openPaths, ['.github/workflows/ci.yml']);
	assert.equal(workspace.activePath, '.github/workflows/ci.yml');
	assert.deepEqual(createWorkspace([]), {
		files: [],
		openPaths: [],
		activePath: null,
		panel: { height: null, collapsed: false },
	});
});

test('a new path is refused with the reason', () => {
	const refused = path => problemOfNewPath(workspace, path);
	const stated = (statement, help = null) => ({ statement, help });
	assert.deepEqual(refused(''), stated('the path is empty'));
	assert.deepEqual(
		refused('/a.yml'),
		stated('the path starts with "/"', 'give a path relative to the repository root'),
	);
	assert.deepEqual(refused('a\\b.yml'), stated('the path holds "\\"', 'separate segments with "/"'));
	assert.deepEqual(refused('a//b.yml'), stated('the path holds an empty segment'));
	assert.deepEqual(refused('./a.yml'), stated('the path holds a "." or ".." segment'));
	assert.deepEqual(refused('a/../b.yml'), stated('the path holds a "." or ".." segment'));
	assert.deepEqual(refused('.github/workflows/ci.yml'), stated('a file with this path exists'));
	assert.deepEqual(refused('.github/workflows/ci.yml/x.yml'), stated('a file stands where this path needs a folder'));
	assert.deepEqual(refused('.github/workflows'), stated('a folder with this path exists'));
	assert.equal(refused('.github/workflows/release.yml'), null);
});

test('opening, creating and editing change the open tabs and the texts', () => {
	const opened = withFileOpened(workspace, action.path);
	assert.deepEqual(opened.openPaths, [workflow.path, action.path]);
	assert.equal(opened.activePath, action.path);
	assert.equal(withFileOpened(opened, action.path).openPaths.length, 2);
	assert.equal(withFileOpened(workspace, 'missing.yml'), workspace);

	const created = withFileCreated(workspace, 'new.yml', 'on: push\n');
	assert.deepEqual(created.files.map(file => file.path), [workflow.path, action.path, 'new.yml']);
	assert.equal(created.activePath, 'new.yml');

	const edited = withText(workspace, workflow.path, 'on: pull_request\n');
	assert.deepEqual(edited.files[0], { path: workflow.path, text: 'on: pull_request\n' });
	assert.equal(edited.files[1], action);
});

test('closing the active tab activates its neighbour', () => {
	const three = withFileOpened(withFileOpened(withFileCreated(workspace, 'new.yml', ''), action.path), workflow.path);
	assert.deepEqual(three.openPaths, [workflow.path, 'new.yml', action.path]);
	const closedFirst = withTabClosed(three, workflow.path);
	assert.equal(closedFirst.activePath, 'new.yml');
	const closedLast = withTabClosed(withFileOpened(three, action.path), action.path);
	assert.equal(closedLast.activePath, 'new.yml');
	const closedInactive = withTabClosed(three, action.path);
	assert.equal(closedInactive.activePath, workflow.path);
	assert.equal(withTabClosed(three, 'missing.yml'), three);
	assert.equal(withTabClosed(workspace, workflow.path).activePath, null);
});

test('deleting removes the file and its tab, renaming keeps both', () => {
	const deleted = withFileDeleted(workspace, workflow.path);
	assert.deepEqual(deleted, {
		files: [action],
		openPaths: [],
		activePath: null,
		panel: { height: null, collapsed: false },
	});
	const renamed = withFileRenamed(workspace, workflow.path, '.github/workflows/build.yml');
	assert.deepEqual(renamed, {
		files: [{ path: '.github/workflows/build.yml', text: workflow.text }, action],
		openPaths: ['.github/workflows/build.yml'],
		activePath: '.github/workflows/build.yml',
		panel: { height: null, collapsed: false },
	});
	assert.equal(withFileRenamed(deleted, 'missing.yml', 'x.yml').activePath, null);
});

test('the file tree lists folders before files, each in name order', () => {
	assert.deepEqual(
		fileTreeOf(['b.yml', 'actions/setup/action.yml', '.github/workflows/ci.yml', 'actions/a.sh', 'a.yml']),
		[
			{
				kind: 'folder',
				name: '.github',
				path: '.github',
				children: [{
					kind: 'folder',
					name: 'workflows',
					path: '.github/workflows',
					children: [{ kind: 'file', name: 'ci.yml', path: '.github/workflows/ci.yml' }],
				}],
			},
			{
				kind: 'folder',
				name: 'actions',
				path: 'actions',
				children: [
					{
						kind: 'folder',
						name: 'setup',
						path: 'actions/setup',
						children: [{ kind: 'file', name: 'action.yml', path: 'actions/setup/action.yml' }],
					},
					{ kind: 'file', name: 'a.sh', path: 'actions/a.sh' },
				],
			},
			{ kind: 'file', name: 'a.yml', path: 'a.yml' },
			{ kind: 'file', name: 'b.yml', path: 'b.yml' },
		],
	);
	assert.deepEqual(fileTreeOf([]), []);
});

test('a stored workspace comes back, and a damaged one gives the fallback', () => {
	const opened = withFileOpened(workspace, action.path);
	assert.deepEqual(workspaceFromStored(storedWorkspace(opened), null), opened);
	const fallback = createWorkspace([]);
	const damaged = [
		null,
		'{',
		'{}',
		JSON.stringify({ files: [{ path: '/abs.yml', text: '' }], openPaths: [], activePath: null }),
		JSON.stringify({ files: [{ path: 'a.yml' }], openPaths: [], activePath: null }),
		JSON.stringify({ files: [workflow, workflow], openPaths: [], activePath: null }),
		JSON.stringify({ files: [workflow], openPaths: ['missing.yml'], activePath: null }),
		JSON.stringify({ files: [workflow], openPaths: [], activePath: workflow.path }),
	];
	for (const stored of damaged) assert.equal(workspaceFromStored(stored, fallback), fallback, String(stored));
});

test('a panel height restores the panel, and collapsing keeps the height', () => {
	const collapsed = withPanelCollapsed(withPanelHeight(workspace, 320), true);
	assert.deepStrictEqual(collapsed.panel, { height: 320, collapsed: true });
	assert.deepStrictEqual(withPanelCollapsed(collapsed, false).panel, { height: 320, collapsed: false });
	assert.deepStrictEqual(withPanelHeight(collapsed, 180).panel, { height: 180, collapsed: false });
	assert.deepStrictEqual(withFileRenamed(collapsed, workflow.path, 'b.yml').panel, { height: 320, collapsed: true });
});

test('a stored panel comes back, and a missing or damaged one gives the default panel with the files', () => {
	const stored = panel => JSON.stringify({ files: [workflow], openPaths: [], activePath: null, panel });
	const panelFromStored = text => workspaceFromStored(text, null).panel;
	assert.deepStrictEqual(panelFromStored(stored({ height: 320, collapsed: true })), {
		height: 320,
		collapsed: true,
	});
	assert.deepStrictEqual(panelFromStored(stored({ height: null, collapsed: false })), {
		height: null,
		collapsed: false,
	});
	const damaged = [
		undefined,
		null,
		{ height: 0, collapsed: false },
		{ height: '320', collapsed: false },
		{ height: 320 },
	];
	const withDefaultPanel = {
		files: [workflow],
		openPaths: [],
		activePath: null,
		panel: { height: null, collapsed: false },
	};
	assert.deepStrictEqual(
		damaged.map(panel => workspaceFromStored(stored(panel), null)),
		damaged.map(() => withDefaultPanel),
	);
});
