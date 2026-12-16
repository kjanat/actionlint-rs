import assert from 'node:assert/strict';
import test from 'node:test';
import {
	createLanguageServerLoop,
	MILLISECONDS_OF_QUIET_BEFORE_AN_ANALYSIS,
	type WebAssemblyLanguageServer,
} from '../../src/shared/webassembly-language-server-loop.ts';

class Trap extends Error {}

class RecordingServer implements WebAssemblyLanguageServer {
	readonly received: unknown[] = [];
	readonly assessmentDates: Date[] = [];
	scheduled = false;
	trapOnNextAnalysis = false;

	handleMessage(jsonText: string): string[] {
		const message: unknown = JSON.parse(jsonText);
		this.received.push(message);
		this.scheduled = true;
		return [JSON.stringify({ jsonrpc: '2.0', method: 'window/logMessage', params: { received: message } })];
	}

	hasScheduledAnalysis(): boolean {
		return this.scheduled;
	}

	runScheduledAnalysis(assessmentDate: Date): string[] {
		this.assessmentDates.push(assessmentDate);
		this.scheduled = false;
		if (this.trapOnNextAnalysis) throw new Trap('unreachable');
		return [JSON.stringify({ jsonrpc: '2.0', method: 'textDocument/publishDiagnostics', params: {} })];
	}
}

function loopWithFakes() {
	const servers: RecordingServer[] = [];
	const posted: unknown[] = [];
	const timers: { callback: () => void; milliseconds: number; cancelled: boolean }[] = [];
	const loop = createLanguageServerLoop({
		createServer: () => {
			const server = new RecordingServer();
			servers.push(server);
			return server;
		},
		post: message => posted.push(message),
		isTrap: error => error instanceof Trap,
		startTimer: (callback, milliseconds) => {
			const timer = { callback, milliseconds, cancelled: false };
			timers.push(timer);
			return () => {
				timer.cancelled = true;
			};
		},
	});
	return { loop, servers, posted, timers };
}

const initialize = { jsonrpc: '2.0', id: 1, method: 'initialize', params: {} };
const opened = {
	jsonrpc: '2.0',
	method: 'textDocument/didOpen',
	params: { textDocument: { uri: 'file:///w/action.yml', languageId: 'yaml', version: 1, text: 'name: a\n' } },
};
const replacedText = {
	jsonrpc: '2.0',
	method: 'textDocument/didChange',
	params: { textDocument: { uri: 'file:///w/action.yml', version: 2 }, contentChanges: [{ text: 'name: b\n' }] },
};

test('each message reaches the server and its answers are posted as objects', () => {
	const { loop, posted } = loopWithFakes();
	loop.receive(initialize);
	assert.deepStrictEqual(posted, [{ jsonrpc: '2.0', method: 'window/logMessage', params: { received: initialize } }]);
});

test('an analysis runs after a quiet time and a newer message replaces the queued one', () => {
	const { loop, posted, servers, timers } = loopWithFakes();
	loop.receive(opened);
	loop.receive(replacedText);
	assert.deepStrictEqual(
		timers.map(({ milliseconds, cancelled }) => [milliseconds, cancelled]),
		[[MILLISECONDS_OF_QUIET_BEFORE_AN_ANALYSIS, true], [MILLISECONDS_OF_QUIET_BEFORE_AN_ANALYSIS, false]],
	);
	posted.length = 0;
	const before = Date.now();
	timers.at(-1)?.callback();
	assert.deepStrictEqual(posted, [{ jsonrpc: '2.0', method: 'textDocument/publishDiagnostics', params: {} }]);
	const [assessmentDate] = servers[0]?.assessmentDates ?? [];
	assert.ok(
		assessmentDate instanceof Date && assessmentDate.getTime() >= before,
		'the loop passes the time of the analysis',
	);
});

test('a trapped server is replaced by one that receives the initialize request and the current documents', () => {
	const { loop, posted, servers, timers } = loopWithFakes();
	loop.receive(initialize);
	loop.receive(opened);
	loop.receive(replacedText);
	const [trapped] = servers;
	if (trapped === undefined) throw new Error('the loop created no server');
	trapped.trapOnNextAnalysis = true;
	posted.length = 0;
	timers.at(-1)?.callback();
	const replacement = servers[1];
	assert.deepStrictEqual(replacement?.received, [
		initialize,
		{ jsonrpc: '2.0', method: 'initialized', params: {} },
		{
			jsonrpc: '2.0',
			method: 'textDocument/didOpen',
			params: { textDocument: { uri: 'file:///w/action.yml', languageId: 'yaml', version: 2, text: 'name: b\n' } },
		},
	]);
	assert.deepStrictEqual(posted[0], {
		jsonrpc: '2.0',
		method: 'window/showMessage',
		params: { type: 1, message: 'the analysis crashed: unreachable' },
	});
});

test('the replacement of a server that trapped in an analysis runs the analysis of the replayed documents', () => {
	const { loop, posted, servers, timers } = loopWithFakes();
	loop.receive(initialize);
	loop.receive(opened);
	const [trapped] = servers;
	if (trapped === undefined) throw new Error('the loop created no server');
	trapped.trapOnNextAnalysis = true;
	const timersBeforeTheTrap = timers.length;
	timers.at(-1)?.callback();
	const queued = timers.slice(timersBeforeTheTrap);
	assert.deepStrictEqual(
		[queued.map(({ milliseconds, cancelled }) => [milliseconds, cancelled]), servers.length],
		[[[MILLISECONDS_OF_QUIET_BEFORE_AN_ANALYSIS, false]], 2],
	);
	posted.length = 0;
	queued[0]?.callback();
	assert.deepStrictEqual(posted, [{ jsonrpc: '2.0', method: 'textDocument/publishDiagnostics', params: {} }]);
});

test('a replacement that traps again on the same documents waits for the next message before it analyzes', () => {
	const { loop, servers, timers } = loopWithFakes();
	loop.receive(initialize);
	loop.receive(opened);
	const [first] = servers;
	if (first === undefined) throw new Error('the loop created no server');
	first.trapOnNextAnalysis = true;
	timers.at(-1)?.callback();
	const second = servers[1];
	if (second === undefined) throw new Error('the loop replaced no server');
	second.trapOnNextAnalysis = true;
	const timersBeforeTheSecondTrap = timers.length;
	timers.at(-1)?.callback();
	assert.deepStrictEqual([servers.length, timers.length], [3, timersBeforeTheSecondTrap]);
	loop.receive(replacedText);
	assert.deepStrictEqual(timers.length, timersBeforeTheSecondTrap + 1);
});

test('a request that traps the server is answered with an internal error', () => {
	const { loop, posted, servers } = loopWithFakes();
	loop.receive(initialize);
	const [first] = servers;
	if (first === undefined) throw new Error('the loop created no server');
	first.handleMessage = () => {
		throw new Trap('unreachable');
	};
	posted.length = 0;
	loop.receive({ jsonrpc: '2.0', id: 7, method: 'textDocument/hover', params: {} });
	assert.deepStrictEqual(posted.slice(0, 2), [
		{ jsonrpc: '2.0', method: 'window/showMessage', params: { type: 1, message: 'the analysis crashed: unreachable' } },
		{ jsonrpc: '2.0', id: 7, error: { code: -32603, message: 'the analysis crashed: unreachable' } },
	]);
});
