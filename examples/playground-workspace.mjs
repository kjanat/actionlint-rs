const LANGUAGE_OF_EXTENSION = new Map([
	['yml', 'yaml'],
	['yaml', 'yaml'],
	['json', 'json'],
	['jsonc', 'json'],
	['toml', 'ini'],
	['sh', 'shell'],
	['bash', 'shell'],
	['ps1', 'powershell'],
	['py', 'python'],
	['js', 'javascript'],
	['mjs', 'javascript'],
	['cjs', 'javascript'],
	['ts', 'typescript'],
	['md', 'markdown'],
]);

export function languageOfPath(path) {
	const name = path.slice(path.lastIndexOf('/') + 1);
	if (name === 'Dockerfile' || name.startsWith('Dockerfile.')) return 'dockerfile';
	const dot = name.lastIndexOf('.');
	return LANGUAGE_OF_EXTENSION.get(dot === -1 ? '' : name.slice(dot + 1).toLowerCase()) ?? 'plaintext';
}

const stated = (statement, help = null) => ({ statement, help });

export function problemOfPath(path) {
	if (path === '') return stated('the path is empty');
	if (path.startsWith('/')) return stated('the path starts with "/"', 'give a path relative to the repository root');
	if (path.includes('\\')) return stated('the path holds "\\"', 'separate segments with "/"');
	const segments = path.split('/');
	if (segments.includes('')) return stated('the path holds an empty segment');
	if (segments.includes('.') || segments.includes('..')) return stated('the path holds a "." or ".." segment');
	return null;
}

const DEFAULT_PANEL = { height: null, collapsed: false };

export function createWorkspace(files) {
	const paths = files.map(file => file.path);
	return { files, openPaths: paths.slice(0, 1), activePath: paths[0] ?? null, panel: DEFAULT_PANEL };
}

const textOf = (workspace, path) => workspace.files.find(file => file.path === path)?.text;

export function problemOfNewPath(workspace, path) {
	const problem = problemOfPath(path);
	if (problem !== null) return problem;
	if (textOf(workspace, path) !== undefined) return stated('a file with this path exists');
	const liesBelowAFile = workspace.files.some(file => path.startsWith(`${file.path}/`));
	const isAFolder = workspace.files.some(file => file.path.startsWith(`${path}/`));
	if (liesBelowAFile) return stated('a file stands where this path needs a folder');
	if (isAFolder) return stated('a folder with this path exists');
	return null;
}

export function withFileOpened(workspace, path) {
	if (textOf(workspace, path) === undefined) return workspace;
	const openPaths = workspace.openPaths.includes(path) ? workspace.openPaths : [...workspace.openPaths, path];
	return { ...workspace, openPaths, activePath: path };
}

export function withFileCreated(workspace, path, text) {
	return withFileOpened({ ...workspace, files: [...workspace.files, { path, text }] }, path);
}

export function withText(workspace, path, text) {
	return { ...workspace, files: workspace.files.map(file => file.path === path ? { path, text } : file) };
}

export function withTabClosed(workspace, path) {
	const index = workspace.openPaths.indexOf(path);
	if (index === -1) return workspace;
	const openPaths = workspace.openPaths.filter(open => open !== path);
	const activePath = workspace.activePath === path
		? openPaths[Math.min(index, openPaths.length - 1)] ?? null
		: workspace.activePath;
	return { ...workspace, openPaths, activePath };
}

export function withFileDeleted(workspace, path) {
	const closed = withTabClosed(workspace, path);
	return { ...closed, files: closed.files.filter(file => file.path !== path) };
}

export function withFileRenamed(workspace, from, to) {
	const renamed = path => path === from ? to : path;
	return {
		...workspace,
		files: workspace.files.map(file => ({ path: renamed(file.path), text: file.text })),
		openPaths: workspace.openPaths.map(renamed),
		activePath: workspace.activePath === null ? null : renamed(workspace.activePath),
	};
}

export function withPanelHeight(workspace, height) {
	return { ...workspace, panel: { height, collapsed: false } };
}

export function withPanelCollapsed(workspace, collapsed) {
	return { ...workspace, panel: { ...workspace.panel, collapsed } };
}

function insertInto(folder, segments, path) {
	const [name, ...rest] = segments;
	if (rest.length === 0) {
		folder.children.push({ kind: 'file', name, path });
		return;
	}
	let child = folder.children.find(entry => entry.kind === 'folder' && entry.name === name);
	if (child === undefined) {
		const parentPath = folder.path === '' ? '' : `${folder.path}/`;
		child = { kind: 'folder', name, path: `${parentPath}${name}`, children: [] };
		folder.children.push(child);
	}
	insertInto(child, rest, path);
}

function sorted(folder) {
	const rank = entry => entry.kind === 'folder' ? 0 : 1;
	folder.children.sort((left, right) => rank(left) - rank(right) || left.name.localeCompare(right.name));
	for (const child of folder.children) if (child.kind === 'folder') sorted(child);
	return folder;
}

export function fileTreeOf(paths) {
	const root = { kind: 'folder', name: '', path: '', children: [] };
	for (const path of paths) insertInto(root, path.split('/'), path);
	return sorted(root).children;
}

export function storedWorkspace(workspace) {
	return JSON.stringify(workspace);
}

const isText = value => typeof value === 'string';

function panelFromStored(panel) {
	const height = panel?.height;
	const wellFormed = (height === null || (Number.isFinite(height) && height > 0))
		&& typeof panel?.collapsed === 'boolean';
	return wellFormed ? { height, collapsed: panel.collapsed } : DEFAULT_PANEL;
}

export function workspaceFromStored(stored, fallback) {
	let parsed;
	try {
		parsed = JSON.parse(stored ?? 'null');
	} catch {
		return fallback;
	}
	const files = parsed?.files;
	const wellFormed = Array.isArray(files)
		&& files.every(file => isText(file?.path) && isText(file?.text) && problemOfPath(file.path) === null)
		&& new Set(files.map(file => file.path)).size === files.length
		&& Array.isArray(parsed.openPaths)
		&& parsed.openPaths.every(path => files.some(file => file.path === path))
		&& (parsed.activePath === null || parsed.openPaths.includes(parsed.activePath));
	return wellFormed
		? {
			files: files.map(({ path, text }) => ({ path, text })),
			openPaths: parsed.openPaths,
			activePath: parsed.activePath,
			panel: panelFromStored(parsed.panel),
		}
		: fallback;
}
