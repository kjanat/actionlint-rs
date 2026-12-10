import { execFile } from 'node:child_process';
import { constants } from 'node:fs';
import { access, stat } from 'node:fs/promises';
import { Worker } from 'node:worker_threads';
import * as vscode from 'vscode';
import {
	LanguageClient,
	type LanguageClientOptions,
	PortMessageReader,
	PortMessageWriter,
} from 'vscode-languageclient/node';
import {
	activateExtension,
	deactivateExtension,
	type ExtensionHost,
	type ExtensionInterface,
	LANGUAGE_CLIENT_ID,
	type RunningLanguageClient,
	SERVER_SETTINGS_SECTION,
} from '../shared/extension-activation.ts';
import type { LanguageServerKind } from '../shared/language-server-kind.ts';
import { webAssemblyModuleMessage } from '../shared/webassembly-module-message.ts';
import { describedRejection, lookUpBinary, type VersionCommandOutcome } from './binary-lookup.ts';
import { chosenLanguageServer } from './language-server-choice.ts';

const VERSION_COMMAND_TIMEOUT_MILLISECONDS = 10_000;
const LANGUAGE_SERVER_ARGUMENTS = ['lsp'];

async function isExecutableFile(path: string): Promise<boolean> {
	try {
		if (!(await stat(path)).isFile()) return false;
		if (process.platform !== 'win32') await access(path, constants.X_OK);
		return true;
	} catch {
		return false;
	}
}

function versionOf(path: string): Promise<VersionCommandOutcome> {
	return new Promise(resolve => {
		execFile(path, ['--version'], { timeout: VERSION_COMMAND_TIMEOUT_MILLISECONDS }, (error, standardOutput) => {
			resolve(error === null ? { kind: 'printed', standardOutput } : { kind: 'failed', detail: error.message });
		});
	});
}

function nodeExtensionHost(context: vscode.ExtensionContext): ExtensionHost {
	return {
		async chooseLanguageServer(log) {
			const configured: unknown = vscode.workspace.getConfiguration(SERVER_SETTINGS_SECTION).get('path');
			const { server, rejected } = await chosenLanguageServer(
				{
					isTrusted: vscode.workspace.isTrusted,
					folderSchemes: (vscode.workspace.workspaceFolders ?? []).map(folder => folder.uri.scheme),
				},
				() =>
					lookUpBinary({
						configuredPath: typeof configured === 'string' ? configured : undefined,
						extensionDirectory: context.extensionUri.fsPath,
						pathVariable: process.env['PATH'],
						platform: process.platform,
						isExecutableFile,
						versionOf,
					}),
			);
			for (const rejection of rejected) log.info(describedRejection(rejection));
			return server;
		},
		createLanguageClient(server, options) {
			return Promise.resolve(languageClientFor(context, server, options));
		},
	};
}

function languageClientFor(
	context: vscode.ExtensionContext,
	server: LanguageServerKind,
	options: LanguageClientOptions,
): RunningLanguageClient {
	switch (server.kind) {
		case 'native-binary':
			return {
				client: new LanguageClient(
					LANGUAGE_CLIENT_ID,
					'actionlint',
					{ command: server.executablePath, args: LANGUAGE_SERVER_ARGUMENTS },
					options,
				),
				release: () => {},
			};
		case 'webassembly-worker': {
			let worker: Worker | undefined;
			const client = new LanguageClient(LANGUAGE_CLIENT_ID, 'actionlint', async () => {
				const bytes = await vscode.workspace.fs.readFile(
					vscode.Uri.joinPath(context.extensionUri, 'dist', 'actionlint_rs_bg.wasm'),
				);
				const started = new Worker(
					vscode.Uri.joinPath(context.extensionUri, 'dist', 'node', 'language-server-worker.cjs').fsPath,
				);
				worker = started;
				started.postMessage(webAssemblyModuleMessage(bytes));
				return { reader: new PortMessageReader(started), writer: new PortMessageWriter(started) };
			}, options);
			return {
				client,
				release: () => {
					void worker?.terminate();
				},
			};
		}
	}
}

export function activate(context: vscode.ExtensionContext): Promise<ExtensionInterface> {
	return activateExtension(context, nodeExtensionHost(context));
}

export function deactivate(): Promise<void> {
	return deactivateExtension();
}
