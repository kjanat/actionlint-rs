import { isJsonObject, stringField } from './json-value-reading.ts';

const WEBASSEMBLY_MODULE_METHOD = 'actionlint/webAssemblyModule';

export interface WebAssemblyModuleMessage {
	readonly method: typeof WEBASSEMBLY_MODULE_METHOD;
	readonly bytes: Uint8Array;
}

export function webAssemblyModuleMessage(bytes: Uint8Array): WebAssemblyModuleMessage {
	return { method: WEBASSEMBLY_MODULE_METHOD, bytes };
}

export function bytesOfWebAssemblyModuleMessage(value: unknown): Uint8Array | undefined {
	if (!isJsonObject(value) || stringField(value, 'method') !== WEBASSEMBLY_MODULE_METHOD) return undefined;
	const bytes = value['bytes'];
	return bytes instanceof Uint8Array ? bytes : undefined;
}
