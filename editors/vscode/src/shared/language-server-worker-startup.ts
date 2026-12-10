import { initSync, LanguageServer } from '../../../../pkg/actionlint_rs.js';
import { isJsonObject, stringField } from './json-value-reading.ts';
import { createLanguageServerLoop, type LanguageServerLoop } from './webassembly-language-server-loop.ts';
import { bytesOfWebAssemblyModuleMessage } from './webassembly-module-message.ts';

const INTERNAL_ERROR = -32603;

export interface WorkerPort {
	post(message: unknown): void;
	onMessage(listener: (message: unknown) => void): void;
}

type WorkerState =
	| { readonly kind: 'loading'; readonly waitingMessages: unknown[] }
	| { readonly kind: 'serving'; readonly loop: LanguageServerLoop }
	| { readonly kind: 'failed'; readonly message: string };

function refuse(port: WorkerPort, message: unknown, failure: string): void {
	if (!isJsonObject(message) || message['id'] === undefined || stringField(message, 'method') === undefined) return;
	port.post({ jsonrpc: '2.0', id: message['id'], error: { code: INTERNAL_ERROR, message: failure } });
}

function webAssemblyRuntimeError(): Function | undefined {
	const webAssembly: unknown = Reflect.get(globalThis, 'WebAssembly');
	if (typeof webAssembly !== 'object' || webAssembly === null) return undefined;
	const runtimeError: unknown = Reflect.get(webAssembly, 'RuntimeError');
	return typeof runtimeError === 'function' ? runtimeError : undefined;
}

function startedLoop(port: WorkerPort): LanguageServerLoop {
	const runtimeError = webAssemblyRuntimeError();
	return createLanguageServerLoop({
		createServer: () => new LanguageServer(),
		post: answer => port.post(answer),
		isTrap: error => runtimeError !== undefined && error instanceof runtimeError,
		startTimer: (callback, milliseconds) => {
			const timer = setTimeout(callback, milliseconds);
			return () => clearTimeout(timer);
		},
	});
}

export function startLanguageServerWorker(port: WorkerPort): void {
	let state: WorkerState = { kind: 'loading', waitingMessages: [] };
	function load(bytes: Uint8Array, waitingMessages: unknown[]): void {
		try {
			initSync({ module: bytes });
			const loop = startedLoop(port);
			state = { kind: 'serving', loop };
			for (const waiting of waitingMessages.splice(0)) loop.receive(waiting);
		} catch (error) {
			const failure = `the WebAssembly language server failed to load: ${
				error instanceof Error ? error.message : String(error)
			}`;
			state = { kind: 'failed', message: failure };
			for (const waiting of waitingMessages.splice(0)) refuse(port, waiting, failure);
		}
	}
	port.onMessage(message => {
		const bytes = bytesOfWebAssemblyModuleMessage(message);
		switch (state.kind) {
			case 'loading':
				if (bytes === undefined) state.waitingMessages.push(message);
				else load(bytes, state.waitingMessages);
				return;
			case 'serving':
				state.loop.receive(message);
				return;
			case 'failed':
				refuse(port, message, state.message);
				return;
		}
	});
}
