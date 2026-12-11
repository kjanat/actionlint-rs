import * as vscode from 'vscode';
import type {
	BaseLanguageClient,
	ClientCapabilities,
	DocumentSelector,
	FeatureState,
	LanguageClientOptions,
	StaticFeature,
} from 'vscode-languageclient';
import { AnalysisNotesStatus, SHOW_ANALYSIS_NOTES_COMMAND } from './analysis-notes-status.ts';
import { ANALYSIS_NOTES_METHOD, parsedAnalysisNotes } from './analysis-notes.ts';
import { describedLanguageServer, type LanguageServerKind } from './language-server-kind.ts';
import { editorUriOfLanguageServerUri, languageServerUriOfEditorUri } from './language-server-uri-mapping.ts';
import { createRemoteDataRetrieval, RETRIEVE_REMOTE_DATA_METHOD } from './remote-data-retrieval.ts';
import { WorkspaceFileFeeder } from './workspace-file-feeder.ts';

export const LANGUAGE_CLIENT_ID = 'actionlint';
export const RESTART_SERVER_COMMAND = 'actionlint.restartServer';
export const SHOW_OUTPUT_CHANNEL_COMMAND = 'actionlint.showOutputChannel';
export const SERVER_SETTINGS_SECTION = 'actionlint.server';

const PATTERNS_OF_DOCUMENTS_THE_CLIENT_SENDS = [
	'**/.github/workflows/*.{yml,yaml}',
	'**/action.{yml,yaml}',
	'**/.github/actionlint.{yaml,yml,json,jsonc,toml}',
];

export interface ExtensionHost {
	chooseLanguageServer(log: vscode.LogOutputChannel): Promise<LanguageServerKind>;
	createLanguageClient(server: LanguageServerKind, options: LanguageClientOptions): Promise<RunningLanguageClient>;
}

export interface RunningLanguageClient {
	readonly client: BaseLanguageClient;
	release(): void;
}

class AnalysisNotesCapability implements StaticFeature {
	fillClientCapabilities(capabilities: ClientCapabilities): void {
		capabilities.experimental = { ...capabilities.experimental, [ANALYSIS_NOTES_METHOD]: true };
	}

	initialize(): void {}

	getState(): FeatureState {
		return { kind: 'static' };
	}

	clear(): void {}
}

function documentSelector(schemes: readonly string[]): DocumentSelector {
	return schemes.flatMap(scheme => PATTERNS_OF_DOCUMENTS_THE_CLIENT_SENDS.map(pattern => ({ scheme, pattern })));
}

function schemesOfTheWorkspace(): string[] {
	const schemes = new Set((vscode.workspace.workspaceFolders ?? []).map(folder => folder.uri.scheme));
	return schemes.size === 0 ? ['file'] : [...schemes];
}

function errorText(error: unknown): string {
	return error instanceof Error ? error.message : String(error);
}

function editorUriOf(languageServerUri: string): vscode.Uri {
	return vscode.Uri.parse(editorUriOfLanguageServerUri(languageServerUri));
}

class LanguageServerSession {
	readonly #host: ExtensionHost;
	readonly #log: vscode.LogOutputChannel;
	readonly #status: AnalysisNotesStatus;
	readonly #shownFailures = new Set<string>();
	#running: { readonly client: RunningLanguageClient; readonly feeder: WorkspaceFileFeeder | undefined } | undefined;
	#transition: Promise<void> = Promise.resolve();
	#description: string | undefined;

	constructor(host: ExtensionHost, log: vscode.LogOutputChannel, status: AnalysisNotesStatus) {
		this.#host = host;
		this.#log = log;
		this.#status = status;
	}

	get description(): string | undefined {
		return this.#description;
	}

	restart(): Promise<void> {
		return this.#inTurn(async () => {
			await this.#stop();
			await this.#start();
		});
	}

	stop(): Promise<void> {
		return this.#inTurn(() => this.#stop());
	}

	#inTurn(work: () => Promise<void>): Promise<void> {
		this.#transition = this.#transition.then(work).catch((error: unknown) => {
			this.#log.error(`the language server session failed: ${errorText(error)}`);
		});
		return this.#transition;
	}

	async #start(): Promise<void> {
		const chosen = await this.#host.chooseLanguageServer(this.#log);
		if (await this.#startWith(chosen)) return;
		if (chosen.kind === 'native-binary') {
			await this.#startWith({ kind: 'webassembly-worker', reason: 'native-binary-failed-to-start' });
		}
	}

	async #startWith(server: LanguageServerKind): Promise<boolean> {
		const description = describedLanguageServer(server);
		this.#log.info(`starting ${description}`);
		const feeder = server.kind === 'webassembly-worker'
			? new WorkspaceFileFeeder({
				sendNotification: (method, params) => running.client.sendNotification(method, params),
				languageServerUriOf: uri => languageServerUriOfEditorUri(uri.toString(), server.kind),
			}, this.#log)
			: undefined;
		const options: LanguageClientOptions = {
			documentSelector: documentSelector(server.kind === 'native-binary' ? ['file'] : schemesOfTheWorkspace()),
			outputChannel: this.#log,
			uriConverters: {
				code2Protocol: uri => languageServerUriOfEditorUri(uri.toString(), server.kind),
				protocol2Code: editorUriOf,
			},
			middleware: feeder?.middleware ?? {},
		};
		const running = await this.#host.createLanguageClient(server, options);
		running.client.registerFeature(new AnalysisNotesCapability());
		running.client.onNotification(ANALYSIS_NOTES_METHOD, (params: unknown) => {
			const parsed = parsedAnalysisNotes(params);
			if (parsed.kind === 'notes') this.#status.showNotes(parsed.notes);
			else this.#log.error(`the server sent unreadable analysis notes: ${parsed.payload}`);
		});
		if (server.kind === 'webassembly-worker') {
			const retrieval = createRemoteDataRetrieval((url, init) => fetch(url, init), () => Date.now());
			running.client.onRequest(RETRIEVE_REMOTE_DATA_METHOD, (params: unknown) => retrieval.answer(params));
		}
		try {
			await running.client.start();
		} catch (error) {
			this.#failedToStart(description, error);
			running.release();
			feeder?.dispose();
			return false;
		}
		this.#running = { client: running, feeder };
		this.#description = description;
		this.#status.showServer(description);
		await feeder?.start();
		return true;
	}

	#failedToStart(description: string, error: unknown): void {
		const message = `${description} failed to start: ${errorText(error)}`;
		this.#log.error(message);
		this.#status.showStopped(message);
		if (this.#shownFailures.has(message)) return;
		this.#shownFailures.add(message);
		void vscode.window.showErrorMessage(`actionlint: ${message}`, 'Show Output').then(choice => {
			if (choice !== undefined) this.#log.show();
		});
	}

	async #stop(): Promise<void> {
		const running = this.#running;
		this.#running = undefined;
		this.#description = undefined;
		if (running === undefined) return;
		running.feeder?.dispose();
		try {
			await running.client.client.dispose();
		} catch (error) {
			this.#log.warn(`the language server stopped with an error: ${errorText(error)}`);
		}
		running.client.release();
	}
}

let activeSession: LanguageServerSession | undefined;

export interface ExtensionInterface {
	languageServerDescription(): string | undefined;
}

export async function activateExtension(
	context: vscode.ExtensionContext,
	host: ExtensionHost,
): Promise<ExtensionInterface> {
	const log = vscode.window.createOutputChannel('actionlint', { log: true });
	const status = new AnalysisNotesStatus(editorUriOf);
	const session = new LanguageServerSession(host, log, status);
	activeSession = session;
	const restart = () => session.restart();
	context.subscriptions.push(
		log,
		status,
		vscode.commands.registerCommand(RESTART_SERVER_COMMAND, restart),
		vscode.commands.registerCommand(SHOW_OUTPUT_CHANNEL_COMMAND, () => log.show()),
		vscode.commands.registerCommand(SHOW_ANALYSIS_NOTES_COMMAND, () => status.pickNote(() => log.show())),
		vscode.workspace.onDidChangeConfiguration(change => {
			if (change.affectsConfiguration(SERVER_SETTINGS_SECTION)) void restart();
		}),
		vscode.workspace.onDidGrantWorkspaceTrust(() => void restart()),
		vscode.workspace.onDidChangeWorkspaceFolders(() => void restart()),
	);
	await restart();
	return { languageServerDescription: () => session.description };
}

export async function deactivateExtension(): Promise<void> {
	const session = activeSession;
	activeSession = undefined;
	await session?.stop();
}
