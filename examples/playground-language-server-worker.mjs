import init, { LanguageServer } from '../pkg/actionlint_rs.js';

const MILLISECONDS_OF_QUIET_BEFORE_AN_ANALYSIS = 200;
const ERROR_MESSAGE_TYPE = 1;
const INTERNAL_ERROR = -32603;

const waitingMessages = [];
let server = null;
let queuedAnalysis = 0;
let initializeRequest = null;
const messagesThatRebuildEachOpenDocument = new Map();

function post(texts) {
	if (texts.length > 0) globalThis.postMessage(texts);
}

function jsonRpcMessageOf(text) {
	try {
		return JSON.parse(text);
	} catch (error) {
		if (error instanceof SyntaxError) return undefined;
		throw error;
	}
}

function documentOpenedWithTheTextOf(opened, change) {
	const { uri, version } = change.params.textDocument;
	const { languageId } = opened.params.textDocument;
	return {
		jsonrpc: '2.0',
		method: 'textDocument/didOpen',
		params: { textDocument: { uri, languageId, version, text: change.params.contentChanges.at(-1).text } },
	};
}

function remember(message) {
	const uri = message?.params?.textDocument?.uri;
	switch (message?.method) {
		case 'initialize':
			initializeRequest = message;
			break;
		case 'textDocument/didOpen':
			messagesThatRebuildEachOpenDocument.set(uri, [message]);
			break;
		case 'textDocument/didChange': {
			const rebuilding = messagesThatRebuildEachOpenDocument.get(uri);
			if (rebuilding === undefined) break;
			const lastChange = message.params.contentChanges.at(-1);
			if (lastChange !== undefined && lastChange.range === undefined) {
				messagesThatRebuildEachOpenDocument.set(uri, [documentOpenedWithTheTextOf(rebuilding[0], message)]);
			} else {
				rebuilding.push(message);
			}
			break;
		}
		case 'textDocument/didClose':
			messagesThatRebuildEachOpenDocument.delete(uri);
			break;
	}
}

/**
 * A Rust panic aborts on `wasm32-unknown-unknown`: the call throws `WebAssembly.RuntimeError` and
 * every later call on that instance fails.
 */
function replaceTheTrappedServer(error, unanswered) {
	clearTimeout(queuedAnalysis);
	const texts = [JSON.stringify({
		jsonrpc: '2.0',
		method: 'window/showMessage',
		params: { type: ERROR_MESSAGE_TYPE, message: `the analysis crashed: ${error.message}` },
	})];
	if (unanswered?.id !== undefined && unanswered.method !== undefined) {
		texts.push(JSON.stringify({
			jsonrpc: '2.0',
			id: unanswered.id,
			error: { code: INTERNAL_ERROR, message: `the analysis crashed: ${error.message}` },
		}));
	}
	server = new LanguageServer();
	if (initializeRequest !== null) {
		server.handleMessage(JSON.stringify(initializeRequest));
		texts.push(...server.handleMessage(JSON.stringify({ jsonrpc: '2.0', method: 'initialized', params: {} })));
		for (const rebuilding of messagesThatRebuildEachOpenDocument.values()) {
			for (const message of rebuilding) texts.push(...server.handleMessage(JSON.stringify(message)));
		}
	}
	post(texts);
}

function runScheduledAnalysis() {
	try {
		post(server.runScheduledAnalysis(new Date()));
	} catch (error) {
		if (!(error instanceof WebAssembly.RuntimeError)) throw error;
		replaceTheTrappedServer(error, undefined);
	}
}

function handle(text) {
	const message = jsonRpcMessageOf(text);
	remember(message);
	try {
		post(server.handleMessage(text));
	} catch (error) {
		if (!(error instanceof WebAssembly.RuntimeError)) throw error;
		replaceTheTrappedServer(error, message);
		return;
	}
	clearTimeout(queuedAnalysis);
	if (server.hasScheduledAnalysis()) {
		queuedAnalysis = setTimeout(runScheduledAnalysis, MILLISECONDS_OF_QUIET_BEFORE_AN_ANALYSIS);
	}
}

globalThis.addEventListener('message', event => {
	if (server === null) waitingMessages.push(event.data);
	else handle(event.data);
});

await init();
server = new LanguageServer();
for (const text of waitingMessages.splice(0)) handle(text);
