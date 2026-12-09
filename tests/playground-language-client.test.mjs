import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import {
	codeActionsOf,
	codeOf,
	createLanguageClient,
	EDIT_OF_OTHER_TEXT,
	hoverOf,
	initializeParams,
	INTERNAL_ERROR,
	lspPositionOf,
	lspRangeOf,
	markerOf,
	METHOD_NOT_FOUND,
	monacoRangeOf,
	monacoWorkspaceEditOf,
	NOTHING_TO_RENAME,
	registerLanguageFeatures,
	rejectionOf,
	renameEditOf,
	renameLocationOf,
	ResponseError,
} from '../examples/playground-language-client.mjs';
import { initSync, LanguageServer } from '../pkg/actionlint_rs.js';

initSync({ module: readFileSync(new URL('../pkg/actionlint_rs_bg.wasm', import.meta.url)) });

const uri = 'file:///workspace/.github/workflows/ci.yml';
const lspRange = (startLine, startCharacter, endLine, endCharacter) => ({
	start: { line: startLine, character: startCharacter },
	end: { line: endLine, character: endCharacter },
});
const monacoRange = (startLineNumber, startColumn, endLineNumber, endColumn) => ({
	startLineNumber,
	startColumn,
	endLineNumber,
	endColumn,
});
const settled = () => new Promise(resolve => setImmediate(resolve));

function recordingClient(requestHandlers = {}) {
	const sent = [];
	const notifications = [];
	const client = createLanguageClient({
		send: text => sent.push(JSON.parse(text)),
		onNotification: (method, params) => notifications.push([method, params]),
		requestHandlers,
	});
	return { client, sent, notifications };
}

test('the client matches responses to its requests and passes notifications on', async () => {
	const { client, sent, notifications } = recordingClient();
	const first = client.request('textDocument/hover', { position: 1 });
	const second = client.request('shutdown', null);
	client.notify('initialized', {});
	assert.deepEqual(sent, [
		{ jsonrpc: '2.0', id: 1, method: 'textDocument/hover', params: { position: 1 } },
		{ jsonrpc: '2.0', id: 2, method: 'shutdown', params: null },
		{ jsonrpc: '2.0', method: 'initialized', params: {} },
	]);
	client.receive(JSON.stringify({ jsonrpc: '2.0', id: 2, result: null }));
	client.receive(JSON.stringify({ jsonrpc: '2.0', id: 9, result: 'nobody asked' }));
	client.receive(JSON.stringify({ jsonrpc: '2.0', id: 1, error: { code: -32602, message: 'invalid' } }));
	client.receive(JSON.stringify({ jsonrpc: '2.0', method: 'window/logMessage', params: { type: 3, message: 'm' } }));
	assert.equal(await second, null);
	await assert.rejects(first, error => error instanceof ResponseError && error.code === -32602);
	assert.deepEqual(notifications, [['window/logMessage', { type: 3, message: 'm' }]]);
});

test('the client answers the requests of the server with results and errors', async () => {
	const { client, sent } = recordingClient({
		answer: async params => ({ echoed: params }),
		nothing: () => undefined,
		refused: () => {
			throw new ResponseError(-32803, 'refused');
		},
		broken: () => {
			throw new TypeError('broken');
		},
	});
	for (const [id, method] of [[1, 'answer'], ['b', 'nothing'], [3, 'refused'], [4, 'broken'], [5, 'unknown']]) {
		client.receive(JSON.stringify({ jsonrpc: '2.0', id, method, params: 7 }));
	}
	await settled();
	assert.deepEqual(sent, [
		{ jsonrpc: '2.0', id: 'b', result: null },
		{ jsonrpc: '2.0', id: 3, error: { code: -32803, message: 'refused' } },
		{ jsonrpc: '2.0', id: 4, error: { code: INTERNAL_ERROR, message: 'broken' } },
		{ jsonrpc: '2.0', id: 5, error: { code: METHOD_NOT_FOUND, message: 'the client does not handle unknown' } },
		{ jsonrpc: '2.0', id: 1, result: { echoed: 7 } },
	]);
});

test('positions and ranges convert between LSP and Monaco', () => {
	assert.deepEqual(monacoRangeOf(lspRange(0, 0, 2, 5)), monacoRange(1, 1, 3, 6));
	assert.deepEqual(lspRangeOf(monacoRange(1, 1, 3, 6)), lspRange(0, 0, 2, 5));
	assert.deepEqual(lspPositionOf({ lineNumber: 4, column: 9 }), { line: 3, character: 8 });
});

test('a diagnostic becomes a marker with its rule, severity and known related locations', () => {
	const diagnostic = {
		range: lspRange(6, 14, 6, 52),
		severity: 1,
		code: 'repository-url-in-uses',
		source: 'actionlint',
		message: 'statement\n\nhelp: help',
		data: { rule: 'vendor-lock-in', statement: 'statement', help: 'help' },
		relatedInformation: [
			{ location: { uri: 'file:///workspace/caller.yml', range: lspRange(2, 4, 2, 8) }, message: 'through' },
			{ location: { uri: 'file:///elsewhere.yml', range: lspRange(0, 0, 0, 1) }, message: 'unknown' },
		],
	};
	const resourceOf = related => related === 'file:///workspace/caller.yml' ? { resource: related } : undefined;
	assert.deepEqual(markerOf(diagnostic, resourceOf), {
		...monacoRange(7, 15, 7, 53),
		severity: 8,
		message: 'statement\n\nhelp: help',
		code: 'vendor-lock-in/repository-url-in-uses',
		source: 'actionlint',
		relatedInformation: [{
			resource: { resource: 'file:///workspace/caller.yml' },
			message: 'through',
			...monacoRange(3, 5, 3, 9),
		}],
	});
	const plain = { range: lspRange(0, 0, 0, 0), code: 'unknown-key', message: 'm' };
	assert.deepEqual(
		[2, 3].map(severity => markerOf({ ...plain, severity }, resourceOf)).map(marker => [
			marker.severity,
			marker.code,
			marker.relatedInformation,
		]),
		[[4, 'unknown-key', []], [2, 'unknown-key', []]],
	);
	assert.equal(codeOf({ code: 'c', data: { rule: 'r' } }), 'r/c');
	assert.throws(() => markerOf({ ...plain, severity: 4 }, resourceOf), {
		message: 'unknown diagnostic severity 4',
	});
});

const modelUri = { toString: () => uri };
const documentAt = version => requested => requested === uri ? { resource: modelUri, versionId: version } : undefined;
const versionedEdit = version => ({
	documentChanges: [{
		textDocument: { uri, version },
		edits: [{ range: lspRange(6, 14, 6, 52), newText: 'actions/checkout@v4' }],
	}],
});

test('an edit applies only to the document version the server read', () => {
	assert.deepEqual(monacoWorkspaceEditOf(versionedEdit(3), documentAt(3)), {
		edits: [{
			resource: modelUri,
			versionId: 3,
			textEdit: { range: monacoRange(7, 15, 7, 53), text: 'actions/checkout@v4' },
		}],
	});
	assert.deepEqual(monacoWorkspaceEditOf(versionedEdit(3), documentAt(4)), { rejectReason: EDIT_OF_OTHER_TEXT });
	assert.deepEqual(monacoWorkspaceEditOf(versionedEdit(3), () => undefined), { rejectReason: EDIT_OF_OTHER_TEXT });
	assert.deepEqual(monacoWorkspaceEditOf({ changes: {} }, documentAt(3)), {
		rejectReason: 'the server answered with an edit without document versions',
	});
	assert.deepEqual(monacoWorkspaceEditOf({ documentChanges: [{ kind: 'create', uri }] }, documentAt(3)), {
		rejectReason: 'the server answered with a create file operation',
	});
	const actions = [
		{ title: 'Write "actions/checkout@v4"', kind: 'quickfix', isPreferred: true, edit: versionedEdit(3) },
		{ title: 'Swap', kind: 'quickfix.needs-review', isPreferred: false, edit: versionedEdit(3) },
		{ title: 'Stale', kind: 'quickfix', edit: versionedEdit(2) },
	];
	assert.deepEqual(
		codeActionsOf(actions, documentAt(3)).map(action => [action.title, action.kind, action.isPreferred]),
		[['Write "actions/checkout@v4"', 'quickfix', true], ['Swap', 'quickfix.needs-review', false]],
	);
});

test('hovers and rename answers become their Monaco forms', () => {
	assert.equal(hoverOf(null), null);
	assert.deepEqual(hoverOf({ contents: { kind: 'markdown', value: '**rule**' }, range: lspRange(0, 0, 0, 4) }), {
		contents: [{ value: '**rule**' }],
		range: monacoRange(1, 1, 1, 5),
	});
	assert.deepEqual(hoverOf({ contents: { kind: 'markdown', value: 'v' } }), { contents: [{ value: 'v' }] });
	assert.deepEqual(renameLocationOf(null), { rejectReason: NOTHING_TO_RENAME });
	assert.deepEqual(renameLocationOf({ range: lspRange(7, 6, 7, 14), placeholder: 'GREETING' }), {
		range: monacoRange(8, 7, 8, 15),
		text: 'GREETING',
	});
	assert.deepEqual(renameLocationOf(lspRange(7, 6, 7, 14)), {
		rejectReason: 'the server answered prepareRename without a placeholder',
	});
	assert.deepEqual(renameEditOf(null, documentAt(3)), { edits: [], rejectReason: NOTHING_TO_RENAME });
	assert.equal(renameEditOf(versionedEdit(3), documentAt(3)).edits.length, 1);
	assert.deepEqual(renameEditOf(versionedEdit(3), documentAt(4)), { edits: [], rejectReason: EDIT_OF_OTHER_TEXT });
	assert.deepEqual(rejectionOf(new ResponseError(-32803, 'refused')), { rejectReason: 'refused' });
	assert.throws(() => rejectionOf(new TypeError('broken')), { message: 'broken' });
});

function clientOfTheWebAssemblyServer() {
	const server = new LanguageServer();
	const notifications = [];
	const client = createLanguageClient({
		send: text => {
			const answers = [...server.handleMessage(text)];
			while (server.hasScheduledAnalysis()) answers.push(...server.runScheduledAnalysis());
			for (const answer of answers) client.receive(answer);
		},
		onNotification: (method, params) => notifications.push([method, params]),
		requestHandlers: {},
	});
	return { client, notifications };
}

function fakeMonaco() {
	const providers = {};
	const register = kind => (selector, provider) => {
		providers[kind] = { selector, provider };
		return { dispose() {} };
	};
	return {
		providers,
		monaco: {
			languages: {
				registerCodeActionProvider: register('codeAction'),
				registerHoverProvider: register('hover'),
				registerRenameProvider: register('rename'),
			},
		},
	};
}

test('the Monaco providers ask the WebAssembly language server for fixes, hovers and renames', async () => {
	const { client, notifications } = clientOfTheWebAssemblyServer();
	const initialized = await client.request('initialize', initializeParams('file:///workspace'));
	assert.deepEqual(initialized.capabilities.renameProvider, { prepareProvider: true });
	client.notify('initialized', {});
	const text = readFileSync(new URL('./fixtures/browser-rename/rename.yml', import.meta.url), 'utf8')
		.replace('    steps:\n', '    steps:\n      - uses: https://github.com/actions/checkout@v4\n');
	let version = 1;
	client.notify('textDocument/didOpen', { textDocument: { uri, languageId: 'yaml', version, text } });
	assert.deepEqual(notifications.map(([method]) => method), [
		'textDocument/publishDiagnostics',
		'actionlint/analysisNotes',
	]);
	assert.equal(codeOf(notifications[0][1].diagnostics[0]), 'vendor-lock-in/repository-url-in-uses');

	const { monaco, providers } = fakeMonaco();
	const model = { uri: modelUri };
	registerLanguageFeatures(monaco, client, {
		uriOf: () => uri,
		documentOf: requested => documentAt(version)(requested),
	});
	assert.deepEqual(Object.values(providers).map(registered => registered.selector), ['*', '*', '*']);

	const findingRange = monacoRangeOf(notifications[0][1].diagnostics[0].range);
	const fixes = await providers.codeAction.provider.provideCodeActions(model, findingRange);
	assert.deepEqual(fixes.actions.map(action => [action.title, action.edit.edits[0].textEdit.text]), [
		['Write "actions/checkout@v4"', 'actions/checkout@v4'],
	]);
	const hover = await providers.hover.provider.provideHover(model, {
		lineNumber: findingRange.startLineNumber,
		column: findingRange.startColumn,
	});
	assert.ok(hover.contents[0].value.startsWith('**vendor-lock-in** `repository-url-in-uses`'));
	assert.equal(await providers.hover.provider.provideHover(model, { lineNumber: 1, column: 1 }), null);

	const greeting = { lineNumber: 8, column: 7 };
	assert.deepEqual(await providers.rename.provider.resolveRenameLocation(model, greeting), {
		range: monacoRange(8, 7, 8, 15),
		text: 'GREETING',
	});
	assert.deepEqual(await providers.rename.provider.resolveRenameLocation(model, { lineNumber: 1, column: 2 }), {
		rejectReason: NOTHING_TO_RENAME,
	});
	const renamed = await providers.rename.provider.provideRenameEdits(model, greeting, 'SALUTATION');
	assert.deepEqual(renamed.edits.map(edit => [edit.versionId, edit.textEdit.text]), [
		[1, 'SALUTATION'],
		[1, 'SALUTATION'],
	]);
	const refused = await providers.rename.provider.provideRenameEdits(model, greeting, 'not a name');
	assert.equal(refused.edits.length, 0);
	assert.equal(typeof refused.rejectReason, 'string');

	version = 2;
	client.notify('textDocument/didChange', {
		textDocument: { uri, version },
		contentChanges: [{ text }],
	});
	version = 3;
	assert.deepEqual(await providers.rename.provider.provideRenameEdits(model, greeting, 'SALUTATION'), {
		edits: [],
		rejectReason: EDIT_OF_OTHER_TEXT,
	});
	assert.deepEqual((await providers.codeAction.provider.provideCodeActions(model, findingRange)).actions, []);
});
