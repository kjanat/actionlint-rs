export type NativeBinaryOrigin = 'setting' | 'bundled-with-the-extension' | 'path-variable';

export type WebAssemblyServerReason =
	| 'web-extension-host'
	| 'untrusted-workspace'
	| 'virtual-workspace'
	| 'no-native-binary'
	| 'native-binary-failed-to-start';

export type LanguageServerKind =
	| {
		readonly kind: 'native-binary';
		readonly executablePath: string;
		readonly origin: NativeBinaryOrigin;
		readonly version: string;
	}
	| { readonly kind: 'webassembly-worker'; readonly reason: WebAssemblyServerReason };

const ORIGIN_WORDS: Readonly<Record<NativeBinaryOrigin, string>> = {
	'setting': 'from the actionlint.server.path setting',
	'bundled-with-the-extension': 'bundled with the extension',
	'path-variable': 'found on PATH',
};

const REASON_WORDS: Readonly<Record<WebAssemblyServerReason, string>> = {
	'web-extension-host': 'the web extension host runs JavaScript and WebAssembly only',
	'untrusted-workspace': 'the workspace is untrusted, and the native server would load the plugins it configures',
	'virtual-workspace': 'the workspace lies on a virtual file system',
	'no-native-binary': 'no actionlint-rs binary was found',
	'native-binary-failed-to-start': 'the native server failed to start',
};

export function describedLanguageServer(server: LanguageServerKind): string {
	switch (server.kind) {
		case 'native-binary':
			return `actionlint ${server.version} at ${server.executablePath}, ${ORIGIN_WORDS[server.origin]}`;
		case 'webassembly-worker':
			return `actionlint WebAssembly server: ${REASON_WORDS[server.reason]}`;
	}
}
