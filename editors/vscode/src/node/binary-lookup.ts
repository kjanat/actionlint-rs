import { posix, win32 } from 'node:path';
import { implementationOfVersionOutput } from './version-output.ts';

export type BinaryOrigin = 'setting' | 'bundled-with-the-extension' | 'path-variable';

export interface BinaryCandidate {
	readonly origin: BinaryOrigin;
	readonly path: string;
}

export type VersionCommandOutcome =
	| { readonly kind: 'printed'; readonly standardOutput: string }
	| { readonly kind: 'failed'; readonly detail: string };

export type CandidateRejectionReason =
	| { readonly kind: 'not-an-executable-file' }
	| { readonly kind: 'version-command-failed'; readonly detail: string }
	| { readonly kind: 'another-implementation'; readonly firstLineOfTheVersion: string };

export interface CandidateRejection {
	readonly candidate: BinaryCandidate;
	readonly reason: CandidateRejectionReason;
}

export type BinaryLookupResult =
	| {
		readonly kind: 'found';
		readonly candidate: BinaryCandidate;
		readonly version: string;
		readonly rejected: readonly CandidateRejection[];
	}
	| { readonly kind: 'not-found'; readonly rejected: readonly CandidateRejection[] };

export interface BinaryLookupEnvironment {
	readonly configuredPath: string | undefined;
	readonly extensionDirectory: string;
	readonly pathVariable: string | undefined;
	readonly platform: NodeJS.Platform;
	isExecutableFile(path: string): Promise<boolean>;
	versionOf(path: string): Promise<VersionCommandOutcome>;
}

export const BUNDLED_BINARY_DIRECTORY = 'server';

function executableName(platform: NodeJS.Platform): string {
	return platform === 'win32' ? 'actionlint.exe' : 'actionlint';
}

export function binaryCandidates(environment: BinaryLookupEnvironment): BinaryCandidate[] {
	const paths = environment.platform === 'win32' ? win32 : posix;
	const name = executableName(environment.platform);
	const configured: BinaryCandidate[] = environment.configuredPath === undefined
			|| environment.configuredPath.trim() === ''
		? []
		: [{ origin: 'setting', path: environment.configuredPath }];
	const bundled: BinaryCandidate = {
		origin: 'bundled-with-the-extension',
		path: paths.join(environment.extensionDirectory, BUNDLED_BINARY_DIRECTORY, name),
	};
	const directories = (environment.pathVariable ?? '')
		.split(paths.delimiter)
		.filter(directory => directory !== '');
	const onThePath: BinaryCandidate[] = [...new Set(directories)].map(directory => ({
		origin: 'path-variable',
		path: paths.join(directory, name),
	}));
	return [...configured, bundled, ...onThePath];
}

async function rejectionOf(
	environment: BinaryLookupEnvironment,
	candidate: BinaryCandidate,
): Promise<CandidateRejectionReason | { readonly kind: 'accepted'; readonly version: string }> {
	if (!(await environment.isExecutableFile(candidate.path))) return { kind: 'not-an-executable-file' };
	const outcome = await environment.versionOf(candidate.path);
	if (outcome.kind === 'failed') return { kind: 'version-command-failed', detail: outcome.detail };
	const implementation = implementationOfVersionOutput(outcome.standardOutput);
	return implementation.kind === 'actionlint-rs'
		? { kind: 'accepted', version: implementation.version }
		: { kind: 'another-implementation', firstLineOfTheVersion: implementation.firstLine };
}

export async function lookUpBinary(environment: BinaryLookupEnvironment): Promise<BinaryLookupResult> {
	const rejected: CandidateRejection[] = [];
	for (const candidate of binaryCandidates(environment)) {
		const verdict = await rejectionOf(environment, candidate);
		if (verdict.kind === 'accepted') return { kind: 'found', candidate, version: verdict.version, rejected };
		if (verdict.kind !== 'not-an-executable-file' || candidate.origin === 'setting') {
			rejected.push({ candidate, reason: verdict });
		}
	}
	return { kind: 'not-found', rejected };
}

export function describedRejection(rejection: CandidateRejection): string {
	const { candidate, reason } = rejection;
	switch (reason.kind) {
		case 'not-an-executable-file':
			return `${candidate.path} is not an executable file`;
		case 'version-command-failed':
			return `${candidate.path} --version failed: ${reason.detail}`;
		case 'another-implementation':
			return `${candidate.path} is another actionlint, its version reads "${reason.firstLineOfTheVersion}"`;
	}
}
