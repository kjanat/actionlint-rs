const VERSION_NUMBER_WITH_PRERELEASE_AND_BUILD = /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/;

export type VersionOutputImplementation =
	| { readonly kind: 'actionlint-rs'; readonly version: string }
	| { readonly kind: 'another-implementation'; readonly firstLine: string };

export function implementationOfVersionOutput(standardOutput: string): VersionOutputImplementation {
	const lines = standardOutput.split(/\r?\n/).map(line => line.trim()).filter(line => line !== '');
	const [firstLine = ''] = lines;
	return lines.length === 1 && VERSION_NUMBER_WITH_PRERELEASE_AND_BUILD.test(firstLine)
		? { kind: 'actionlint-rs', version: firstLine }
		: { kind: 'another-implementation', firstLine };
}
