import type { LanguageServerKind } from './language-server-kind.ts';

const FILE_SCHEME = 'file';
const VIRTUAL_WORKSPACE_DIRECTORY = 'file:///virtual-workspace/';
const AUTHORITY_MARK = '@';
const URI_PARTS = /^([A-Za-z][A-Za-z0-9+.-]*):(?:\/\/([^/?#]*))?([^?#]*)$/;

export function languageServerUriOfEditorUri(editorUri: string, server: LanguageServerKind['kind']): string {
	const parts = URI_PARTS.exec(editorUri);
	if (parts === null) return editorUri;
	const [, scheme = '', authority = '', path = ''] = parts;
	if (scheme.toLowerCase() === FILE_SCHEME && (authority === '' || server === 'native-binary')) return editorUri;
	const pathFromTheRoot = path.startsWith('/') ? path : `/${path}`;
	return `${VIRTUAL_WORKSPACE_DIRECTORY}${encodeURIComponent(scheme)}/${AUTHORITY_MARK}${
		encodeURIComponent(authority)
	}${pathFromTheRoot}`;
}

export function editorUriOfLanguageServerUri(languageServerUri: string): string {
	if (!languageServerUri.startsWith(VIRTUAL_WORKSPACE_DIRECTORY)) return languageServerUri;
	const rest = languageServerUri.slice(VIRTUAL_WORKSPACE_DIRECTORY.length);
	const schemeEnd = rest.indexOf('/');
	if (schemeEnd === -1) return languageServerUri;
	const authorityEnd = rest.indexOf('/', schemeEnd + 1);
	const markedAuthority = rest.slice(schemeEnd + 1, authorityEnd === -1 ? undefined : authorityEnd);
	if (!markedAuthority.startsWith(AUTHORITY_MARK)) return languageServerUri;
	const scheme = decodeURIComponent(rest.slice(0, schemeEnd));
	const authority = decodeURIComponent(markedAuthority.slice(AUTHORITY_MARK.length));
	const path = authorityEnd === -1 ? '/' : rest.slice(authorityEnd);
	return authority === '' ? `${scheme}:${path}` : `${scheme}://${authority}${path}`;
}
