import * as vscode from 'vscode';
import { LanguageClient } from 'vscode-languageclient/browser';
import {
	activateExtension,
	deactivateExtension,
	type ExtensionHost,
	type ExtensionInterface,
	LANGUAGE_CLIENT_ID,
} from '../shared/extension-activation.ts';
import { webAssemblyModuleMessage } from '../shared/webassembly-module-message.ts';

function webExtensionHost(context: vscode.ExtensionContext): ExtensionHost {
	return {
		chooseLanguageServer: () => Promise.resolve({ kind: 'webassembly-worker', reason: 'web-extension-host' }),
		async createLanguageClient(server, options) {
			if (server.kind !== 'webassembly-worker') {
				throw new Error('the web extension host runs the WebAssembly language server only');
			}
			const bytes = await vscode.workspace.fs.readFile(
				vscode.Uri.joinPath(context.extensionUri, 'dist', 'actionlint_rs_bg.wasm'),
			);
			const worker = new Worker(
				vscode.Uri.joinPath(context.extensionUri, 'dist', 'web', 'language-server-worker.js').toString(true),
			);
			worker.postMessage(webAssemblyModuleMessage(bytes));
			return {
				client: new LanguageClient(LANGUAGE_CLIENT_ID, 'actionlint', worker, options),
				release: () => worker.terminate(),
			};
		},
	};
}

export function activate(context: vscode.ExtensionContext): Promise<ExtensionInterface> {
	return activateExtension(context, webExtensionHost(context));
}

export function deactivate(): Promise<void> {
	return deactivateExtension();
}
