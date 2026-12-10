import * as vscode from 'vscode';
import type { Middleware } from 'vscode-languageclient';
import {
	decisionForWorkspaceFile,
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
};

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
			await this.#inOrder(document.uri, () => this.#feed(document.uri));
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
		const found = await Promise.all(GLOBS_OF_FILES_THE_SERVER_READS.map(glob => vscode.workspace.findFiles(glob)));
		await Promise.all(found.flat().map(uri => this.#inOrder(uri, () => this.#feed(uri))));
	}

	dispose(): void {
		for (const subscription of this.#subscriptions.splice(0)) subscription.dispose();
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
		const key = uri.toString();
		const path = pathInsideItsWorkspaceFolder(uri);
		if (this.#documentsOfTheEditor.has(key) || path === undefined) return;
		const decision = decisionForWorkspaceFile(path);
		if (decision.kind === 'skip') return;
		let text: string;
		try {
			text = new TextDecoder().decode(await vscode.workspace.fs.readFile(uri));
		} catch (error) {
			this.#log.warn(`${key} is not sent to the language server: ${errorText(error)}`);
			await this.#withdraw(uri);
			return;
		}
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
				textDocument: { uri: languageServerUri, languageId: LANGUAGE_OF_FILE[decision.file](path), version, text },
			}));
	}

	async #withdraw(uri: vscode.Uri): Promise<void> {
		const key = uri.toString();
		if (this.#documentsOfTheEditor.has(key) || !this.#fedVersions.delete(key)) return;
		await this.#connection.sendNotification('textDocument/didClose', {
			textDocument: { uri: this.#connection.languageServerUriOf(uri) },
		});
	}
}
