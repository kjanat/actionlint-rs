import assert from 'node:assert/strict';
import test from 'node:test';
import {
	createRetrievedRemoteDataStore,
	FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS,
	FILE_SIZE_LIMIT_IN_BYTES,
	lintUntilRemoteDataIsRetrieved,
	retrieveRemoteData,
	urlOfRemoteRequest,
} from '../examples/playground-remote-retrieval.mjs';

const COMMIT = '11d5960a326750d5838078e36cf38b85af677262';
const commitOfCheckoutV4 = { kind: 'commit-of-revision', owner: 'actions', repository: 'checkout', gitRef: 'v4' };
const manifestOfCheckout = {
	kind: 'text-of-file',
	owner: 'actions',
	repository: 'checkout',
	commit: COMMIT,
	path: 'action.yml',
};

function answering(status, body, headers = {}) {
	const requests = [];
	const fetch = async (url, options) => {
		requests.push({ url, headers: options.headers });
		return new Response(body, { status, headers });
	};
	return { fetch, requests };
}

const retrievedBy = async (request, status, body, headers) =>
	(await retrieveRemoteData(request, answering(status, body, headers).fetch)).retrieved;

test('a request names the GitHub address that answers it', () => {
	assert.equal(urlOfRemoteRequest(commitOfCheckoutV4), 'https://api.github.com/repos/actions/checkout/commits/v4');
	assert.equal(
		urlOfRemoteRequest({ ...commitOfCheckoutV4, gitRef: 'release/1 #2' }),
		'https://api.github.com/repos/actions/checkout/commits/release%2F1%20%232',
	);
	assert.equal(
		urlOfRemoteRequest({ ...manifestOfCheckout, path: 'sub dir/action.yml' }),
		`https://raw.githubusercontent.com/actions/checkout/${COMMIT}/sub%20dir/action.yml`,
	);
	assert.throws(() => urlOfRemoteRequest({ kind: 'surprise' }), { message: 'unknown remote request kind surprise' });
});

test('the commit of a revision is asked for as a bare commit id', async () => {
	const { fetch, requests } = answering(200, `${COMMIT.toUpperCase()}\n`);
	assert.deepEqual(await retrieveRemoteData(commitOfCheckoutV4, fetch), {
		...commitOfCheckoutV4,
		retrieved: { kind: 'commit', commit: COMMIT },
	});
	assert.deepEqual(requests, [{
		url: 'https://api.github.com/repos/actions/checkout/commits/v4',
		headers: { Accept: 'application/vnd.github.sha' },
	}]);
});

test('GitHub answers for a revision become found, missing or failed', async () => {
	assert.deepEqual(await retrievedBy(commitOfCheckoutV4, 404, ''), { kind: 'revision-not-found' });
	assert.deepEqual(await retrievedBy(commitOfCheckoutV4, 422, ''), { kind: 'revision-not-found' });
	assert.deepEqual(await retrievedBy(commitOfCheckoutV4, 200, 'v4'), {
		kind: 'retrieval-failed',
		detail: 'GitHub answered with an invalid commit id',
	});
	assert.deepEqual(await retrievedBy(commitOfCheckoutV4, 500, ''), {
		kind: 'retrieval-failed',
		detail: 'GitHub answered with status 500',
	});
	assert.deepEqual(await retrievedBy(commitOfCheckoutV4, 403, '', { 'x-ratelimit-remaining': '0' }), {
		kind: 'retrieval-failed',
		detail: 'GitHub answered with status 403: this address used up its hourly allowance of requests without a token',
	});
	assert.deepEqual(await retrievedBy(commitOfCheckoutV4, 403, '', { 'x-ratelimit-remaining': '7' }), {
		kind: 'retrieval-failed',
		detail: 'GitHub answered with status 403',
	});
});

test('GitHub answers for a file become text, missing or failed', async () => {
	const plainText = { 'content-type': 'text/plain; charset=utf-8' };
	const { fetch, requests } = answering(200, 'name: Checkout\n', plainText);
	assert.deepEqual(await retrieveRemoteData(manifestOfCheckout, fetch), {
		...manifestOfCheckout,
		retrieved: { kind: 'text', text: 'name: Checkout\n' },
	});
	assert.deepEqual(requests, [{
		url: `https://raw.githubusercontent.com/actions/checkout/${COMMIT}/action.yml`,
		headers: {},
	}]);
	assert.deepEqual(await retrievedBy(manifestOfCheckout, 404, ''), { kind: 'file-not-found' });
	assert.deepEqual(await retrievedBy(manifestOfCheckout, 502, ''), {
		kind: 'retrieval-failed',
		detail: 'GitHub answered with status 502',
	});
	assert.deepEqual(await retrievedBy(manifestOfCheckout, 200, '<html>', { 'content-type': 'text/html' }), {
		kind: 'retrieval-failed',
		detail: 'GitHub answered with media type text/html',
	});
	assert.deepEqual(
		await retrievedBy(manifestOfCheckout, 200, new Uint8Array(FILE_SIZE_LIMIT_IN_BYTES + 1), plainText),
		{ kind: 'retrieval-failed', detail: 'the file is larger than the size limit' },
	);
	assert.deepEqual(await retrievedBy(manifestOfCheckout, 200, new Uint8Array([0xff, 0xfe]), plainText), {
		kind: 'retrieval-failed',
		detail: 'the file is not UTF-8 text',
	});
});

test('a request the network refuses is a failed retrieval with the cause', async () => {
	const refusing = async () => {
		throw new TypeError('Failed to fetch');
	};
	assert.deepEqual((await retrieveRemoteData(commitOfCheckoutV4, refusing)).retrieved, {
		kind: 'retrieval-failed',
		detail: 'Failed to fetch',
	});
});

test('the store keeps an answer and repeats a failed retrieval after a minute', async () => {
	let time = 0;
	let status = 500;
	const store = createRetrievedRemoteDataStore({
		fetch: async () => new Response(COMMIT, { status }),
		now: () => time,
	});
	await store.retrieve([commitOfCheckoutV4]);
	assert.deepEqual(store.retrievedRemoteData().map(data => data.retrieved.kind), ['retrieval-failed']);
	time = FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS - 1;
	assert.equal(store.retrievedRemoteData().length, 1);
	time = FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS;
	assert.deepEqual(store.retrievedRemoteData(), []);
	status = 200;
	await store.retrieve([commitOfCheckoutV4]);
	time += 10 * FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS;
	assert.deepEqual(store.retrievedRemoteData(), [{
		...commitOfCheckoutV4,
		retrieved: { kind: 'commit', commit: COMMIT },
	}]);
});

function lintThatNeeds(requestsInOrder) {
	return retrieved => ({
		answered: retrieved.length,
		unansweredRemoteRequests: requestsInOrder.slice(retrieved.length, retrieved.length + 1),
	});
}

test('linting repeats until the check has every answer, and reports each result', async () => {
	const store = createRetrievedRemoteDataStore({
		fetch: async url =>
			url.startsWith('https://api.github.com/')
				? new Response(COMMIT, { status: 200 })
				: new Response('name: Checkout\n', { status: 200, headers: { 'content-type': 'text/plain' } }),
		now: () => 0,
	});
	const reported = [];
	await lintUntilRemoteDataIsRetrieved({
		lint: lintThatNeeds([commitOfCheckoutV4, manifestOfCheckout]),
		store,
		onResult: (result, progress) => reported.push([result.answered, progress.retrieving]),
		isSuperseded: () => false,
	});
	assert.deepEqual(reported, [[0, 1], [1, 1], [2, 0]]);
});

test('a superseded lint stops after the retrieval it waited for', async () => {
	const store = createRetrievedRemoteDataStore({
		fetch: async () => new Response(COMMIT, { status: 200 }),
		now: () => 0,
	});
	const reported = [];
	await lintUntilRemoteDataIsRetrieved({
		lint: lintThatNeeds([commitOfCheckoutV4, manifestOfCheckout]),
		store,
		onResult: result => reported.push(result.answered),
		isSuperseded: () => true,
	});
	assert.deepEqual(reported, [0]);
	assert.equal(store.retrievedRemoteData().length, 1);
});

test('linting ends after twelve rounds when the check keeps asking', async () => {
	let asked = 0;
	const store = createRetrievedRemoteDataStore({
		fetch: async () => new Response(COMMIT, { status: 200 }),
		now: () => 0,
	});
	const reported = [];
	await lintUntilRemoteDataIsRetrieved({
		lint: () => ({
			unansweredRemoteRequests: [{ ...commitOfCheckoutV4, gitRef: `v${asked += 1}` }],
		}),
		store,
		onResult: (_result, progress) => reported.push(progress.retrieving),
		isSuperseded: () => false,
	});
	assert.deepEqual(reported, [...Array(12).fill(1), 0]);
});
