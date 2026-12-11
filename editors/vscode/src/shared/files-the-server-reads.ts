import { parse } from 'yaml';
import { isJsonObject, objectField, stringField } from './json-value-reading.ts';

export const GLOBS_OF_FILES_THE_SERVER_READS = [
	'**/.github/actionlint.{yaml,yml,json,jsonc,toml}',
	'**/.github/workflows/*.{yml,yaml}',
	'**/action.{yml,yaml}',
	'**/{Dockerfile,dockerfile}',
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
const DOCKERFILE_NAMES = new Set(['Dockerfile', 'dockerfile']);
const DIRECTORY_OF_INSTALLED_PACKAGES = 'node_modules';

export type FileTheServerReads =
	| 'configuration-file'
	| 'workflow'
	| 'action-manifest'
	| 'dockerfile'
	| 'javascript-file';

export interface ExecutionFileOfAnAction {
	readonly pathInsideTheActionDirectory: string;
	readonly file: Extract<FileTheServerReads, 'dockerfile' | 'javascript-file'>;
}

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
	if (DOCKERFILE_NAMES.has(name)) return 'dockerfile';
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

const JAVASCRIPT_EXECUTION_KEYS = ['pre', 'main', 'post'] as const;
const REGISTRY_IMAGE_PREFIX = 'docker://';
const EXPRESSION_START = '${{';

function parsedManifest(manifestText: string): unknown {
	try {
		return parse(manifestText, { logLevel: 'silent' });
	} catch {
		return undefined;
	}
}

export function executionFilesOfActionManifest(manifestText: string): ExecutionFileOfAnAction[] {
	const manifest = parsedManifest(manifestText);
	const runs = isJsonObject(manifest) ? objectField(manifest, 'runs') : undefined;
	if (runs === undefined) return [];
	const named: ExecutionFileOfAnAction[] = [];
	for (const key of JAVASCRIPT_EXECUTION_KEYS) {
		const path = stringField(runs, key);
		if (path !== undefined) named.push({ pathInsideTheActionDirectory: path, file: 'javascript-file' });
	}
	const image = stringField(runs, 'image');
	if (image !== undefined && !image.startsWith(REGISTRY_IMAGE_PREFIX)) {
		named.push({ pathInsideTheActionDirectory: image, file: 'dockerfile' });
	}
	return named.filter(({ pathInsideTheActionDirectory }) =>
		pathInsideTheActionDirectory.trim() !== '' && !pathInsideTheActionDirectory.includes(EXPRESSION_START)
	);
}
