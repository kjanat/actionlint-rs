import * as vscode from 'vscode';
import type { Middleware } from 'vscode-languageclient';
import {
	decisionForWorkspaceFile,
	executionFilesOfActionManifest,
	type FileTheServerReads,
	GLOBS_OF_FILES_THE_SERVER_READS,
} from './files-the-server-reads.ts';

export interface FeederConnection {
	sendNotification(method: string, params: unknown): Promise<void>;
	languageServerUriOf(uri: vscode.Uri): string;
}

const LANGUAGE_OF_FILE: Readonly<Record<FileTheServerReads, (path: string) => string>> = {
	'configuration-file': path =>
		path.endsWith('.toml') ? 'toml' : path.endsWith('.yaml') || path.endsWith('.yml') ? 'yaml' : 'json',
	'workflow': () => 'yaml',
	'action-manifest': () => 'yaml',
	'dockerfile': () => 'dockerfile',
	'javascript-file': () => 'javascript',
};

interface ExecutionFilesOfAManifest {
	readonly files: ReadonlyMap<string, { readonly uri: vscode.Uri; readonly file: FileTheServerReads }>;
	readonly watchers: readonly vscode.Disposable[];
}

function pathInsideItsWorkspaceFolder(uri: vscode.Uri): string | undefined {
	const folder = vscode.workspace.getWorkspaceFolder(uri);
	if (folder === undefined) return undefined;
	const folderPath = folder.uri.path.endsWith('/') ? folder.uri.path : `${folder.uri.path}/`;
	return uri.path.startsWith(folderPath) ? uri.path.slice(folderPath.length) : undefined;
}

function errorText(error: unknown): string {
	return error instanceof Error ? error.message : String(error);
}

export class WorkspaceFileFeeder implements vscode.Disposable {
	readonly #connection: FeederConnection;
	readonly #log: vscode.LogOutputChannel;
	readonly #documentsOfTheEditor = new Set<string>();
	readonly #fedVersions = new Map<string, number>();
	readonly #subscriptions: vscode.Disposable[] = [];
	readonly #workOfEachFile = new Map<string, Promise<void>>();
	readonly #executionFilesOfEachManifest = new Map<string, ExecutionFilesOfAManifest>();
	#nextVersion = 1;

	constructor(connection: FeederConnection, log: vscode.LogOutputChannel) {
		this.#connection = connection;
		this.#log = log;
	}

	readonly middleware: Pick<Middleware, 'didOpen' | 'didClose'> = {
		didOpen: async (document, next) => {
			const key = document.uri.toString();
			this.#documentsOfTheEditor.add(key);
			if (this.#fedVersions.delete(key)) {
				await this.#connection.sendNotification('textDocument/didClose', {
					textDocument: { uri: this.#connection.languageServerUriOf(document.uri) },
				});
			}
			await next(document);
		},
		didClose: async (document, next) => {
			await next(document);
			this.#documentsOfTheEditor.delete(document.uri.toString());
			const executionFile = this.#followedExecutionFile(document.uri);
			await this.#inOrder(
				document.uri,
				() =>
					executionFile === undefined
						? this.#feed(document.uri)
						: this.#sendExecutionFile(document.uri, executionFile),
			);
		},
	};

	async start(): Promise<void> {
		for (const glob of GLOBS_OF_FILES_THE_SERVER_READS) {
			const watcher = vscode.workspace.createFileSystemWatcher(glob);
			this.#subscriptions.push(
				watcher,
				watcher.onDidCreate(uri => void this.#inOrder(uri, () => this.#feed(uri))),
				watcher.onDidChange(uri => void this.#inOrder(uri, () => this.#feed(uri))),
				watcher.onDidDelete(uri => void this.#inOrder(uri, () => this.#withdraw(uri))),
			);
		}
		const found = await Promise.all(
			GLOBS_OF_FILES_THE_SERVER_READS.map(glob => vscode.workspace.findFiles(glob, null)),
		);
		await Promise.all(found.flat().map(uri => this.#inOrder(uri, () => this.#feed(uri))));
	}

	dispose(): void {
		for (const subscription of this.#subscriptions.splice(0)) subscription.dispose();
		for (const { watchers } of this.#executionFilesOfEachManifest.values()) {
			for (const watcher of watchers) watcher.dispose();
		}
		this.#executionFilesOfEachManifest.clear();
	}

	#inOrder(uri: vscode.Uri, work: () => Promise<void>): Promise<void> {
		const key = uri.toString();
		const earlier = this.#workOfEachFile.get(key) ?? Promise.resolve();
		const next = earlier.then(work).catch((error: unknown) => {
			this.#log.error(`${key} could not be sent to the language server: ${errorText(error)}`);
		});
		this.#workOfEachFile.set(key, next);
		void next.then(() => {
			if (this.#workOfEachFile.get(key) === next) this.#workOfEachFile.delete(key);
		});
		return next;
	}

	async #feed(uri: vscode.Uri): Promise<void> {
		const path = pathInsideItsWorkspaceFolder(uri);
		if (path === undefined) return;
		const decision = decisionForWorkspaceFile(path);
		if (decision.kind === 'skip') return;
		await this.#send(uri, path, decision.file);
	}

	async #send(uri: vscode.Uri, path: string, file: FileTheServerReads): Promise<void> {
		const key = uri.toString();
		if (this.#documentsOfTheEditor.has(key) && file !== 'action-manifest') return;
		let text: string;
		try {
			text = new TextDecoder().decode(await vscode.workspace.fs.readFile(uri));
		} catch (error) {
			this.#log.warn(`${key} is not sent to the language server: ${errorText(error)}`);
			await this.#withdraw(uri);
			return;
		}
		if (file === 'action-manifest') this.#followExecutionFiles(uri, text);
		if (this.#documentsOfTheEditor.has(key)) return;
		const version = this.#nextVersion++;
		const languageServerUri = this.#connection.languageServerUriOf(uri);
		const wasFed = this.#fedVersions.has(key);
		this.#fedVersions.set(key, version);
		await (wasFed
			? this.#connection.sendNotification('textDocument/didChange', {
				textDocument: { uri: languageServerUri, version },
				contentChanges: [{ text }],
			})
			: this.#connection.sendNotification('textDocument/didOpen', {
				textDocument: { uri: languageServerUri, languageId: LANGUAGE_OF_FILE[file](path), version, text },
			}));
	}

	#followExecutionFiles(manifest: vscode.Uri, manifestText: string): void {
		const directory = vscode.Uri.joinPath(manifest, '..');
		const files = new Map<string, { uri: vscode.Uri; file: FileTheServerReads }>();
		for (const { pathInsideTheActionDirectory, file } of executionFilesOfActionManifest(manifestText)) {
			const uri = vscode.Uri.joinPath(directory, pathInsideTheActionDirectory);
			files.set(uri.toString(), { uri, file });
		}
		this.#stopFollowingExecutionFiles(manifest, files);
		const watchers = [...files.values()].map(({ uri, file }) => {
			const watcher = vscode.workspace.createFileSystemWatcher(
				new vscode.RelativePattern(vscode.Uri.joinPath(uri, '..'), uri.path.slice(uri.path.lastIndexOf('/') + 1)),
			);
			const feed = () => void this.#inOrder(uri, () => this.#sendExecutionFile(uri, file));
			return vscode.Disposable.from(
				watcher,
				watcher.onDidCreate(feed),
				watcher.onDidChange(feed),
				watcher.onDidDelete(() => void this.#inOrder(uri, () => this.#withdraw(uri))),
			);
		});
		this.#executionFilesOfEachManifest.set(manifest.toString(), { files, watchers });
		for (const { uri, file } of files.values()) {
			void this.#inOrder(uri, () => this.#sendExecutionFile(uri, file));
		}
	}

	#stopFollowingExecutionFiles(manifest: vscode.Uri, stillNamed: ReadonlyMap<string, unknown>): void {
		const key = manifest.toString();
		const followed = this.#executionFilesOfEachManifest.get(key);
		if (followed === undefined) return;
		this.#executionFilesOfEachManifest.delete(key);
		for (const watcher of followed.watchers) watcher.dispose();
		for (const [fileKey, { uri }] of followed.files) {
			const namedElsewhere = stillNamed.has(fileKey)
				|| [...this.#executionFilesOfEachManifest.values()].some(({ files }) => files.has(fileKey));
			const path = pathInsideItsWorkspaceFolder(uri);
			const foundByAGlob = path !== undefined && decisionForWorkspaceFile(path).kind === 'send';
			if (!namedElsewhere && !foundByAGlob) void this.#inOrder(uri, () => this.#withdraw(uri));
		}
	}

	#followedExecutionFile(uri: vscode.Uri): FileTheServerReads | undefined {
		const key = uri.toString();
		for (const { files } of this.#executionFilesOfEachManifest.values()) {
			const followed = files.get(key);
			if (followed !== undefined) return followed.file;
		}
		return undefined;
	}

	async #sendExecutionFile(uri: vscode.Uri, file: FileTheServerReads): Promise<void> {
		const path = pathInsideItsWorkspaceFolder(uri);
		if (path === undefined) return;
		await this.#send(uri, path, file);
	}

	async #withdraw(uri: vscode.Uri): Promise<void> {
		const key = uri.toString();
		this.#stopFollowingExecutionFiles(uri, new Map());
		if (this.#documentsOfTheEditor.has(key) || !this.#fedVersions.delete(key)) return;
		await this.#connection.sendNotification('textDocument/didClose', {
			textDocument: { uri: this.#connection.languageServerUriOf(uri) },
		});
	}
}
