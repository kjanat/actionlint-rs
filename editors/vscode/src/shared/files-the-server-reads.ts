export const GLOBS_OF_FILES_THE_SERVER_READS = [
	'**/.github/actionlint.{yaml,yml,json,jsonc,toml}',
	'**/.github/workflows/*.{yml,yaml}',
	'**/action.{yml,yaml}',
	'**/Dockerfile',
] as const;

const CONFIGURATION_FILE_NAMES = new Set([
	'actionlint.yaml',
	'actionlint.yml',
	'actionlint.json',
	'actionlint.jsonc',
	'actionlint.toml',
]);
const WORKFLOW_EXTENSIONS = ['.yml', '.yaml'];
const ACTION_MANIFEST_NAMES = new Set(['action.yml', 'action.yaml']);
const DOCKERFILE_NAME = 'Dockerfile';
const DIRECTORY_OF_INSTALLED_PACKAGES = 'node_modules';

export type FileTheServerReads = 'configuration-file' | 'workflow' | 'action-manifest' | 'dockerfile';

export type WorkspaceFileDecision =
	| { readonly kind: 'send'; readonly file: FileTheServerReads }
	| { readonly kind: 'skip'; readonly reason: 'unread-by-the-server' | 'inside-installed-packages' };

function isWorkflowName(name: string): boolean {
	return WORKFLOW_EXTENSIONS.some(extension => name.length > extension.length && name.endsWith(extension));
}

function fileTheServerReads(segments: readonly string[]): FileTheServerReads | undefined {
	const name = segments.at(-1);
	const parent = segments.at(-2);
	const grandparent = segments.at(-3);
	if (name === undefined) return undefined;
	if (parent === '.github' && CONFIGURATION_FILE_NAMES.has(name)) return 'configuration-file';
	if (grandparent === '.github' && parent === 'workflows' && isWorkflowName(name)) return 'workflow';
	if (ACTION_MANIFEST_NAMES.has(name)) return 'action-manifest';
	if (name === DOCKERFILE_NAME) return 'dockerfile';
	return undefined;
}

export function decisionForWorkspaceFile(pathInsideTheWorkspaceFolder: string): WorkspaceFileDecision {
	const segments = pathInsideTheWorkspaceFolder.split('/').filter(segment => segment !== '');
	if (segments.includes(DIRECTORY_OF_INSTALLED_PACKAGES)) {
		return { kind: 'skip', reason: 'inside-installed-packages' };
	}
	const file = fileTheServerReads(segments);
	return file === undefined ? { kind: 'skip', reason: 'unread-by-the-server' } : { kind: 'send', file };
}
