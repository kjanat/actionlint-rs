import type { LanguageServerKind } from '../shared/language-server-kind.ts';
import type { BinaryLookupResult, CandidateRejection } from './binary-lookup.ts';

export interface WorkspaceOfTheChoice {
	readonly isTrusted: boolean;
	readonly folderSchemes: readonly string[];
}

export interface LanguageServerChoice {
	readonly server: LanguageServerKind;
	readonly rejected: readonly CandidateRejection[];
}

export async function chosenLanguageServer(
	workspace: WorkspaceOfTheChoice,
	lookUpBinary: () => Promise<BinaryLookupResult>,
): Promise<LanguageServerChoice> {
	if (!workspace.isTrusted) {
		return { server: { kind: 'webassembly-worker', reason: 'untrusted-workspace' }, rejected: [] };
	}
	if (workspace.folderSchemes.some(scheme => scheme !== 'file')) {
		return { server: { kind: 'webassembly-worker', reason: 'virtual-workspace' }, rejected: [] };
	}
	const found = await lookUpBinary();
	return found.kind === 'found'
		? {
			server: {
				kind: 'native-binary',
				executablePath: found.candidate.path,
				origin: found.candidate.origin,
				version: found.version,
			},
			rejected: found.rejected,
		}
		: { server: { kind: 'webassembly-worker', reason: 'no-native-binary' }, rejected: found.rejected };
}
