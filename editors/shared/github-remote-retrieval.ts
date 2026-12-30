export const GITHUB_API_ORIGIN = 'https://api.github.com';
export const GITHUB_RAW_FILE_ORIGIN = 'https://raw.githubusercontent.com';
export const COMMIT_ID_MEDIA_TYPE = 'application/vnd.github.sha';
export const FILE_SIZE_LIMIT_IN_BYTES = 1 << 20;
export const FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS = 60_000;
const REVISION_LIFETIME_MILLISECONDS = 24 * 60 * 60 * 1000;

const RAW_FILE_MEDIA_TYPE = 'text/plain';
const COMMIT_ID = /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/i;

export type RemoteRequest =
	| {
		readonly kind: 'commit-of-revision';
		readonly owner: string;
		readonly repository: string;
		readonly gitRef: string;
	}
	| {
		readonly kind: 'text-of-file';
		readonly owner: string;
		readonly repository: string;
		readonly commit: string;
		readonly path: string;
	};

type Failed = { readonly kind: 'retrieval-failed'; readonly detail: string };
type RetrievedRevision =
	| { readonly kind: 'commit'; readonly commit: string }
	| { readonly kind: 'revision-not-found' }
	| Failed;
type RetrievedFile =
	| { readonly kind: 'text'; readonly text: string }
	| { readonly kind: 'file-not-found' }
	| Failed;

export type RetrievedRemoteData =
	| (Extract<RemoteRequest, { kind: 'commit-of-revision' }> & { readonly retrieved: RetrievedRevision })
	| (Extract<RemoteRequest, { kind: 'text-of-file' }> & { readonly retrieved: RetrievedFile });

export type FetchFunction = (url: string, init: { readonly headers: Record<string, string> }) => Promise<Response>;

function urlOf(origin: string, segments: readonly string[]): string {
	return `${origin}/${segments.map(encodeURIComponent).join('/')}`;
}

export function urlOfRemoteRequest(request: RemoteRequest): string {
	switch (request.kind) {
		case 'commit-of-revision':
			return urlOf(GITHUB_API_ORIGIN, ['repos', request.owner, request.repository, 'commits', request.gitRef]);
		case 'text-of-file':
			return urlOf(GITHUB_RAW_FILE_ORIGIN, [
				request.owner,
				request.repository,
				request.commit,
				...request.path.split('/'),
			]);
	}
	const unknownKind: unknown = Reflect.get(request, 'kind');
	throw new Error(`unknown remote request kind ${String(unknownKind)}`);
}

function failed(detail: string): Failed {
	return { kind: 'retrieval-failed', detail };
}

function statusDetail(response: Response): string {
	const usedUpTheHourlyAllowance = (response.status === 403 || response.status === 429)
		&& response.headers.get('x-ratelimit-remaining') === '0';
	return usedUpTheHourlyAllowance
		? `GitHub answered with status ${response.status}: this address used up its hourly allowance of requests without a token`
		: `GitHub answered with status ${response.status}`;
}

async function retrievedCommitOfRevision(response: Response, gitRef: string): Promise<RetrievedRevision> {
	if (response.status === 404) return { kind: 'revision-not-found' };
	if (response.status === 422) {
		const error: unknown = await response.json().catch(() => undefined);
		if (
			typeof error === 'object' && error !== null && 'message' in error
			&& error.message === `No commit found for SHA: ${gitRef}`
		) {
			return { kind: 'revision-not-found' };
		}
	}
	if (response.status !== 200) return failed(statusDetail(response));
	const commit = (await response.text()).trim();
	return COMMIT_ID.test(commit)
		? { kind: 'commit', commit: commit.toLowerCase() }
		: failed('GitHub answered with an invalid commit id');
}

async function retrievedTextOfFile(response: Response): Promise<RetrievedFile> {
	if (response.status === 404) return { kind: 'file-not-found' };
	if (response.status !== 200) return failed(statusDetail(response));
	const mediaType = (response.headers.get('content-type') ?? '').split(';')[0]?.trim() ?? '';
	if (mediaType !== RAW_FILE_MEDIA_TYPE) return failed(`GitHub answered with media type ${mediaType || 'none'}`);
	const bytes = new Uint8Array(await response.arrayBuffer());
	if (bytes.length > FILE_SIZE_LIMIT_IN_BYTES) return failed('the file is larger than the size limit');
	try {
		return { kind: 'text', text: new TextDecoder('utf-8', { fatal: true }).decode(bytes) };
	} catch {
		return failed('the file is not UTF-8 text');
	}
}

export async function retrieveRemoteData(request: RemoteRequest, fetch: FetchFunction): Promise<RetrievedRemoteData> {
	const headers: Record<string, string> = request.kind === 'commit-of-revision' ? { Accept: COMMIT_ID_MEDIA_TYPE } : {};
	try {
		const response = await fetch(urlOfRemoteRequest(request), { headers });
		return request.kind === 'commit-of-revision'
			? { ...request, retrieved: await retrievedCommitOfRevision(response, request.gitRef) }
			: { ...request, retrieved: await retrievedTextOfFile(response) };
	} catch (error) {
		return { ...request, retrieved: failed(error instanceof Error ? error.message : String(error)) };
	}
}

function keyOf(request: RemoteRequest): string {
	return JSON.stringify(
		request.kind === 'commit-of-revision'
			? [request.kind, request.owner, request.repository, request.gitRef]
			: [request.kind, request.owner, request.repository, request.commit, request.path],
	);
}

export interface RetrievedRemoteDataStore {
	answer(requests: readonly RemoteRequest[]): Promise<RetrievedRemoteData[]>;
}

export function createRetrievedRemoteDataStore(
	{ fetch, now }: { readonly fetch: FetchFunction; readonly now: () => number },
): RetrievedRemoteDataStore {
	const entries = new Map<string, { readonly data: RetrievedRemoteData; readonly retrievedAt: number }>();
	const pending = new Map<string, Promise<RetrievedRemoteData>>();
	function isCurrent({ data, retrievedAt }: { readonly data: RetrievedRemoteData; readonly retrievedAt: number }) {
		if (data.retrieved.kind === 'text') return true;
		// HEAD verifies repository access, so refresh it with the missing ref.
		const lifetime = data.kind === 'commit-of-revision' && data.gitRef !== 'HEAD' && data.retrieved.kind === 'commit'
			? REVISION_LIFETIME_MILLISECONDS
			: FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS;
		return now() - retrievedAt < lifetime;
	}
	async function answerTo(request: RemoteRequest): Promise<RetrievedRemoteData> {
		const key = keyOf(request);
		const entry = entries.get(key);
		if (entry !== undefined && isCurrent(entry)) return entry.data;
		const inFlight = pending.get(key);
		if (inFlight !== undefined) return inFlight;
		const retrieval = retrieveRemoteData(request, fetch);
		pending.set(key, retrieval);
		try {
			const data = await retrieval;
			if (pending.get(key) !== retrieval) return data;
			if (data.retrieved.kind === 'revision-not-found' || data.retrieved.kind === 'file-not-found') {
				const head = keyOf({
					kind: 'commit-of-revision',
					owner: request.owner,
					repository: request.repository,
					gitRef: 'HEAD',
				});
				if (entries.get(head)?.data.retrieved.kind === 'commit') entries.delete(head);
				if (head !== key) pending.delete(head);
			}
			entries.set(key, { data, retrievedAt: now() });
			return data;
		} finally {
			if (pending.get(key) === retrieval) pending.delete(key);
		}
	}
	return {
		answer: requests => Promise.all(requests.map(answerTo)),
	};
}
