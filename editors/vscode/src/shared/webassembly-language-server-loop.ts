import { arrayField, isJsonObject, type JsonObject, objectField, stringField } from './json-value-reading.ts';

export const MILLISECONDS_OF_QUIET_BEFORE_AN_ANALYSIS = 200;
const ERROR_MESSAGE_TYPE = 1;
const INTERNAL_ERROR = -32603;

export interface WebAssemblyLanguageServer {
	handleMessage(jsonText: string): string[];
	hasScheduledAnalysis(): boolean;
	runScheduledAnalysis(assessmentDate: Date): string[];
}

export interface LanguageServerLoopHost {
	createServer(): WebAssemblyLanguageServer;
	post(message: unknown): void;
	isTrap(error: unknown): boolean;
	startTimer(callback: () => void, milliseconds: number): () => void;
}

export interface LanguageServerLoop {
	receive(message: unknown): void;
}

function uriOfTextDocument(message: JsonObject): string | undefined {
	const params = objectField(message, 'params');
	const textDocument = params === undefined ? undefined : objectField(params, 'textDocument');
	return textDocument === undefined ? undefined : stringField(textDocument, 'uri');
}

function documentOpenedWithTheTextOf(opened: JsonObject, change: JsonObject): JsonObject | undefined {
	const openedDocument = objectField(objectField(opened, 'params') ?? {}, 'textDocument');
	const changeParams = objectField(change, 'params');
	const changedDocument = changeParams === undefined ? undefined : objectField(changeParams, 'textDocument');
	const lastChange = changeParams === undefined ? undefined : arrayField(changeParams, 'contentChanges')?.at(-1);
	const text = isJsonObject(lastChange) ? stringField(lastChange, 'text') : undefined;
	if (openedDocument === undefined || changedDocument === undefined || text === undefined) return undefined;
	return {
		jsonrpc: '2.0',
		method: 'textDocument/didOpen',
		params: { textDocument: { ...openedDocument, version: changedDocument['version'], text } },
	};
}

function replacesTheWholeText(change: JsonObject): boolean {
	const params = objectField(change, 'params');
	const lastChange = params === undefined ? undefined : arrayField(params, 'contentChanges')?.at(-1);
	return isJsonObject(lastChange) && lastChange['range'] === undefined;
}

function errorMessageOf(error: unknown): string {
	return error instanceof Error ? error.message : String(error);
}

function parsedServerMessages(texts: readonly string[]): unknown[] {
	return texts.map((text): unknown => JSON.parse(text));
}

export function createLanguageServerLoop(host: LanguageServerLoopHost): LanguageServerLoop {
	let server = host.createServer();
	let cancelQueuedAnalysis: (() => void) | undefined;
	let initializeRequest: JsonObject | undefined;
	let trappedSinceTheLastClientMessage = false;
	const messagesThatRebuildEachOpenDocument = new Map<string, JsonObject[]>();

	function post(texts: readonly string[]): void {
		for (const message of parsedServerMessages(texts)) host.post(message);
	}

	function remember(message: JsonObject): void {
		const uri = uriOfTextDocument(message);
		switch (stringField(message, 'method')) {
			case 'initialize':
				initializeRequest = message;
				return;
			case 'textDocument/didOpen':
				if (uri !== undefined) messagesThatRebuildEachOpenDocument.set(uri, [message]);
				return;
			case 'textDocument/didChange': {
				const rebuilding = uri === undefined ? undefined : messagesThatRebuildEachOpenDocument.get(uri);
				const [opened] = rebuilding ?? [];
				if (uri === undefined || rebuilding === undefined || opened === undefined) return;
				const reopened = replacesTheWholeText(message) ? documentOpenedWithTheTextOf(opened, message) : undefined;
				if (reopened === undefined) rebuilding.push(message);
				else messagesThatRebuildEachOpenDocument.set(uri, [reopened]);
				return;
			}
			case 'textDocument/didClose':
				if (uri !== undefined) messagesThatRebuildEachOpenDocument.delete(uri);
				return;
		}
	}

	function replaceTheTrappedServer(error: unknown, unanswered: JsonObject | undefined): void {
		cancelQueuedAnalysis?.();
		cancelQueuedAnalysis = undefined;
		const trappedAgainOnTheSameInput = trappedSinceTheLastClientMessage;
		trappedSinceTheLastClientMessage = true;
		const crashed = `the analysis crashed: ${errorMessageOf(error)}`;
		host.post({ jsonrpc: '2.0', method: 'window/showMessage', params: { type: ERROR_MESSAGE_TYPE, message: crashed } });
		const id = unanswered?.['id'];
		if (unanswered !== undefined && id !== undefined && stringField(unanswered, 'method') !== undefined) {
			host.post({ jsonrpc: '2.0', id, error: { code: INTERNAL_ERROR, message: crashed } });
		}
		server = host.createServer();
		if (initializeRequest === undefined) return;
		server.handleMessage(JSON.stringify(initializeRequest));
		post(server.handleMessage(JSON.stringify({ jsonrpc: '2.0', method: 'initialized', params: {} })));
		for (const rebuilding of messagesThatRebuildEachOpenDocument.values()) {
			for (const message of rebuilding) post(server.handleMessage(JSON.stringify(message)));
		}
		if (!trappedAgainOnTheSameInput) queueTheScheduledAnalysis();
	}

	function queueTheScheduledAnalysis(): void {
		cancelQueuedAnalysis?.();
		cancelQueuedAnalysis = server.hasScheduledAnalysis()
			? host.startTimer(runScheduledAnalysis, MILLISECONDS_OF_QUIET_BEFORE_AN_ANALYSIS)
			: undefined;
	}

	function runScheduledAnalysis(): void {
		cancelQueuedAnalysis = undefined;
		try {
			post(server.runScheduledAnalysis(new Date()));
		} catch (error) {
			if (!host.isTrap(error)) throw error;
			replaceTheTrappedServer(error, undefined);
		}
	}

	return {
		receive(message) {
			trappedSinceTheLastClientMessage = false;
			const object = isJsonObject(message) ? message : undefined;
			if (object !== undefined) remember(object);
			try {
				post(server.handleMessage(JSON.stringify(message)));
			} catch (error) {
				if (!host.isTrap(error)) throw error;
				replaceTheTrappedServer(error, object);
				return;
			}
			queueTheScheduledAnalysis();
		},
	};
}
