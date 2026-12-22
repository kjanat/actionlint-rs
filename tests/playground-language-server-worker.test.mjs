import assert from 'node:assert/strict';
import { registerHooks } from 'node:module';
import test, { mock } from 'node:test';

const worker = new URL('../examples/playground-language-server-worker.mjs', import.meta.url).href;

const packageStub = {
	instances: 0,
	handled: [],
	analyses: [],
	assessmentDates: [],
	analysisIsScheduled: false,
	analysisTraps: false,
	messageThatTraps: null,
	answers: new Map(),
	initialized: Promise.withResolvers(),
	initCalled: Promise.withResolvers(),
};
packageStub.init = () => {
	packageStub.initCalled.resolve();
	return packageStub.initialized.promise;
};
packageStub.LanguageServer = class {
	constructor() {
		packageStub.instances += 1;
		this.instance = packageStub.instances;
	}
	handleMessage(text) {
		if (text === packageStub.messageThatTraps) throw new WebAssembly.RuntimeError('unreachable');
		packageStub.handled.push([this.instance, text]);
		return packageStub.answers.get(text) ?? [];
	}
	hasScheduledAnalysis() {
		return packageStub.analysisIsScheduled;
	}
	runScheduledAnalysis(assessmentDate) {
		if (packageStub.analysisTraps) throw new WebAssembly.RuntimeError('unreachable');
		packageStub.assessmentDates.push(assessmentDate);
		packageStub.analyses.push(this.instance);
		packageStub.analysisIsScheduled = false;
		return [`analysis ${packageStub.analyses.length}`];
	}
};
globalThis.actionlintPackageStubOfTheWorkerTest = packageStub;

const packageStubModule = `data:text/javascript,${
	encodeURIComponent(`
	const stub = globalThis.actionlintPackageStubOfTheWorkerTest;
	export default stub.init;
	export const LanguageServer = stub.LanguageServer;
`)
}`;

registerHooks({
	resolve(specifier, context, nextResolve) {
		return specifier === '../pkg/actionlint_rs.js' && context.parentURL === worker
			? { url: packageStubModule, shortCircuit: true }
			: nextResolve(specifier, context);
	},
});

const messageListeners = [];
const posted = [];
globalThis.addEventListener = (type, listener) => {
	if (type === 'message') messageListeners.push(listener);
};
globalThis.postMessage = texts => posted.push(texts);
const receive = text => messageListeners.forEach(listener => listener({ data: text }));

mock.timers.enable({ apis: ['setTimeout'] });
const workerLoaded = import(worker);

test('messages that arrive before the package is ready are handled in order once it is', async () => {
	await packageStub.initCalled.promise;
	packageStub.answers.set('first', ['answer to first']);
	receive('first');
	receive('second');
	assert.deepStrictEqual(packageStub.handled, []);
	packageStub.initialized.resolve();
	await workerLoaded;
	assert.deepStrictEqual(packageStub.handled.splice(0), [[1, 'first'], [1, 'second']]);
	assert.deepStrictEqual(posted.splice(0), [['answer to first']]);
});

test('a scheduled analysis runs after 200 ms without a message, and a message restarts the wait', () => {
	packageStub.analysisIsScheduled = true;
	receive('third');
	mock.timers.tick(199);
	receive('fourth');
	mock.timers.tick(199);
	assert.deepStrictEqual([packageStub.analyses, posted.splice(0)], [[], []]);
	mock.timers.tick(1);
	assert.deepStrictEqual([packageStub.analyses, posted.splice(0)], [[1], [['analysis 1']]]);
	assert.deepStrictEqual(packageStub.assessmentDates.map(date => date instanceof Date), [true]);
	mock.timers.tick(1000);
	assert.deepStrictEqual([packageStub.analyses, posted.splice(0)], [[1], []]);
});

test('a message that schedules no analysis cancels the wait of an earlier one', () => {
	packageStub.analysisIsScheduled = true;
	receive('fifth');
	packageStub.analysisIsScheduled = false;
	receive('sixth');
	mock.timers.tick(1000);
	assert.deepStrictEqual([packageStub.analyses, posted.splice(0)], [[1], []]);
	packageStub.handled.splice(0);
});

const workflow = 'file:///workspace/.github/workflows/ci.yml';
const action = 'file:///workspace/action.yml';
const notification = (method, params) => JSON.stringify({ jsonrpc: '2.0', method, params });
const initialize = JSON.stringify({ jsonrpc: '2.0', id: 1, method: 'initialize', params: { capabilities: {} } });
const initialized = notification('initialized', {});
const opened = (uri, version, text) =>
	notification('textDocument/didOpen', { textDocument: { uri, languageId: 'yaml', version, text } });
const replaced = (uri, version, text) =>
	notification('textDocument/didChange', { textDocument: { uri, version }, contentChanges: [{ text }] });
const inserted = (uri, version, text) =>
	notification('textDocument/didChange', {
		textDocument: { uri, version },
		contentChanges: [{ range: { start: { line: 0, character: 0 }, end: { line: 0, character: 0 } }, text }],
	});
const crashShown = notification('window/showMessage', { type: 1, message: 'the analysis crashed: unreachable' });

test('an analysis that traps shows one message, and a new instance receives initialize and the open documents', () => {
	packageStub.answers.set(initialize, ['initialize result']);
	receive(initialize);
	receive(initialized);
	receive(opened(workflow, 1, 'on: push\n'));
	receive(replaced(workflow, 2, 'on: pull_request\n'));
	receive(inserted(workflow, 3, '# top\n'));
	receive(opened(action, 1, 'name: Setup\n'));
	receive(opened('file:///workspace/closed.yml', 1, 'on: push\n'));
	receive(notification('textDocument/didClose', { textDocument: { uri: 'file:///workspace/closed.yml' } }));
	packageStub.handled.splice(0);
	posted.splice(0);

	packageStub.analysisIsScheduled = true;
	packageStub.analysisTraps = true;
	receive(replaced(action, 2, 'name: Set up\n'));
	packageStub.handled.splice(0);
	mock.timers.tick(200);
	assert.deepStrictEqual(posted.splice(0), [[crashShown]]);
	assert.deepStrictEqual(packageStub.handled.splice(0), [
		[2, initialize],
		[2, initialized],
		[2, opened(workflow, 2, 'on: pull_request\n')],
		[2, inserted(workflow, 3, '# top\n')],
		[2, opened(action, 2, 'name: Set up\n')],
	]);
	mock.timers.tick(1000);
	assert.deepStrictEqual([packageStub.analyses, posted.splice(0)], [[1], []]);
});

test('the change after a trap is analysed by the new instance', () => {
	packageStub.analysisTraps = false;
	const change = replaced(action, 3, 'name: Setup again\n');
	receive(change);
	mock.timers.tick(200);
	assert.deepStrictEqual(packageStub.handled.splice(0), [[2, change]]);
	assert.deepStrictEqual([packageStub.analyses, posted.splice(0)], [[1, 2], [['analysis 2']]]);
});

test('a request that traps is answered with an error, and its instance is replaced', () => {
	const hover = JSON.stringify({ jsonrpc: '2.0', id: 7, method: 'textDocument/hover', params: {} });
	packageStub.messageThatTraps = hover;
	packageStub.analysisIsScheduled = false;
	receive(hover);
	packageStub.messageThatTraps = null;
	assert.deepStrictEqual(posted.splice(0), [[
		crashShown,
		JSON.stringify({ jsonrpc: '2.0', id: 7, error: { code: -32603, message: 'the analysis crashed: unreachable' } }),
	]]);
	assert.deepStrictEqual(packageStub.handled.splice(0).map(([instance]) => instance), [3, 3, 3, 3, 3]);
});
