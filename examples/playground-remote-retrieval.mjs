export const GITHUB_API_ORIGIN = 'https://api.github.com';
export const GITHUB_RAW_FILE_ORIGIN = 'https://raw.githubusercontent.com';
export const COMMIT_ID_MEDIA_TYPE = 'application/vnd.github.sha';
export const FILE_SIZE_LIMIT_IN_BYTES = 1 << 20;
export const FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS = 60_000;
export const MOST_ROUNDS_OF_RETRIEVAL_FOR_ONE_LINT = 12;

const RAW_FILE_MEDIA_TYPE = 'text/plain';
const COMMIT_ID = /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/i;

function urlOf(origin, segments) {
	return `${origin}/${segments.map(encodeURIComponent).join('/')}`;
}

export function urlOfRemoteRequest(request) {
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
	throw new Error(`unknown remote request kind ${request.kind}`);
}

function failed(detail) {
	return { kind: 'retrieval-failed', detail };
}

function statusDetail(response) {
	const usedUpTheHourlyAllowance = (response.status === 403 || response.status === 429)
		&& response.headers.get('x-ratelimit-remaining') === '0';
	return usedUpTheHourlyAllowance
		? `GitHub answered with status ${response.status}: this address used up its hourly allowance of requests without a token`
		: `GitHub answered with status ${response.status}`;
}

async function retrievedCommitOfRevision(response) {
	if (response.status === 404 || response.status === 422) return { kind: 'revision-not-found' };
	if (response.status !== 200) return failed(statusDetail(response));
	const commit = (await response.text()).trim();
	return COMMIT_ID.test(commit)
		? { kind: 'commit', commit: commit.toLowerCase() }
		: failed('GitHub answered with an invalid commit id');
}

async function retrievedTextOfFile(response) {
	if (response.status === 404) return { kind: 'file-not-found' };
	if (response.status !== 200) return failed(statusDetail(response));
	const mediaType = (response.headers.get('content-type') ?? '').split(';')[0].trim();
	if (mediaType !== RAW_FILE_MEDIA_TYPE) return failed(`GitHub answered with media type ${mediaType || 'none'}`);
	const bytes = new Uint8Array(await response.arrayBuffer());
	if (bytes.length > FILE_SIZE_LIMIT_IN_BYTES) return failed('the file is larger than the size limit');
	try {
		return { kind: 'text', text: new TextDecoder('utf-8', { fatal: true }).decode(bytes) };
	} catch {
		return failed('the file is not UTF-8 text');
	}
}

export async function retrieveRemoteData(request, fetch) {
	const headers = request.kind === 'commit-of-revision' ? { Accept: COMMIT_ID_MEDIA_TYPE } : {};
	let retrieved;
	try {
		const response = await fetch(urlOfRemoteRequest(request), { headers });
		retrieved = request.kind === 'commit-of-revision'
			? await retrievedCommitOfRevision(response)
			: await retrievedTextOfFile(response);
	} catch (error) {
		retrieved = failed(error instanceof Error ? error.message : String(error));
	}
	return { ...request, retrieved };
}

const keyOf = request =>
	JSON.stringify(
		request.kind === 'commit-of-revision'
			? [request.kind, request.owner, request.repository, request.gitRef]
			: [request.kind, request.owner, request.repository, request.commit, request.path],
	);

export function createRetrievedRemoteDataStore({ fetch, now }) {
	const entries = new Map();
	const isCurrent = entry =>
		entry.data.retrieved.kind !== 'retrieval-failed'
		|| now() - entry.retrievedAt < FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS;
	return {
		retrievedRemoteData() {
			return [...entries.values()].filter(isCurrent).map(entry => entry.data);
		},
		async retrieve(requests) {
			const retrieved = await Promise.all(requests.map(request => retrieveRemoteData(request, fetch)));
			for (const data of retrieved) entries.set(keyOf(data), { data, retrievedAt: now() });
		},
	};
}

export async function lintUntilRemoteDataIsRetrieved({ lint, store, onResult, isSuperseded }) {
	for (let round = 0; round < MOST_ROUNDS_OF_RETRIEVAL_FOR_ONE_LINT; round += 1) {
		const result = lint(store.retrievedRemoteData());
		const requests = result.unansweredRemoteRequests;
		onResult(result, { retrieving: requests.length });
		if (requests.length === 0) return;
		await store.retrieve(requests);
		if (isSuperseded()) return;
	}
	onResult(lint(store.retrievedRemoteData()), { retrieving: 0 });
}
