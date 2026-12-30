import assert from 'node:assert/strict';
import test from 'node:test';
import {
	createRetrievedRemoteDataStore,
	FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS,
	FILE_SIZE_LIMIT_IN_BYTES,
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
	assert.deepEqual(await retrievedBy(commitOfCheckoutV4, 422, '{"message":"No commit found for SHA: v4"}'), {
		kind: 'revision-not-found',
	});
	for (const body of ['', 'invalid', '{"message":"Validation Failed"}', '{"message":"No commit found for SHA: v2"}']) {
		assert.deepEqual(await retrievedBy(commitOfCheckoutV4, 422, body), {
			kind: 'retrieval-failed',
			detail: 'GitHub answered with status 422',
		});
	}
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

test('the store answers from what it retrieved and repeats a failed retrieval after a minute', async () => {
	let time = 0;
	let status = 500;
	let fetched = 0;
	const store = createRetrievedRemoteDataStore({
		fetch: async () => {
			fetched += 1;
			return new Response(COMMIT, { status });
		},
		now: () => time,
	});
	const kinds = async () => (await store.answer([commitOfCheckoutV4])).map(data => data.retrieved.kind);
	assert.deepEqual(await kinds(), ['retrieval-failed']);
	time = FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS - 1;
	assert.deepEqual(await kinds(), ['retrieval-failed']);
	assert.equal(fetched, 1);
	time = FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS;
	status = 200;
	assert.deepEqual(await store.answer([commitOfCheckoutV4]), [{
		...commitOfCheckoutV4,
		retrieved: { kind: 'commit', commit: COMMIT },
	}]);
	time += 10 * FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS;
	assert.deepEqual(await kinds(), ['commit']);
	assert.equal(fetched, 2);
});

test('the store refreshes access with missing refs and expires named revisions but retains immutable text', async () => {
	let time = 0;
	const store = createRetrievedRemoteDataStore({
		fetch: async () =>
			new Response(COMMIT, { status: time === 0 ? 200 : 404, headers: { 'content-type': 'text/plain' } }),
		now: () => time,
	});
	const requests = [{ ...commitOfCheckoutV4, gitRef: 'HEAD' }, commitOfCheckoutV4, manifestOfCheckout];
	const kinds = async () => (await store.answer(requests)).map(data => data.retrieved.kind);
	assert.deepEqual(await kinds(), ['commit', 'commit', 'text']);
	time = FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS;
	assert.deepEqual(await kinds(), ['revision-not-found', 'commit', 'text']);
	time = 24 * 60 * 60 * 1000;
	assert.deepEqual(await kinds(), ['revision-not-found', 'revision-not-found', 'text']);
});

test('overlapping requests for one revision share the fetch and refresh together after expiry', async () => {
	let fetched = 0;
	let time = 0;
	const store = createRetrievedRemoteDataStore({
		fetch: async () => {
			fetched += 1;
			return new Response(COMMIT, { status: time === 0 ? 404 : 200 });
		},
		now: () => time,
	});
	const overlap = () => Promise.all([store.answer([commitOfCheckoutV4]), store.answer([commitOfCheckoutV4])]);
	assert.deepEqual((await overlap()).flat().map(data => data.retrieved.kind), [
		'revision-not-found',
		'revision-not-found',
	]);
	assert.equal(fetched, 1);
	time = FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS;
	assert.deepEqual((await overlap()).flat().map(data => data.retrieved.kind), ['commit', 'commit']);
	assert.equal(fetched, 2);
});

test('a fresh miss requires new access evidence only for the affected repository', async () => {
	for (const miss of [commitOfCheckoutV4, manifestOfCheckout]) {
		let time = 0;
		let fetched = 0;
		const store = createRetrievedRemoteDataStore({
			fetch: async () => {
				fetched += 1;
				return new Response(COMMIT, { status: time === 0 ? 200 : 404 });
			},
			now: () => time,
		});
		const head = { ...commitOfCheckoutV4, gitRef: 'HEAD' };
		const unrelated = { ...head, repository: 'other' };
		const kinds = async requests => (await store.answer(requests)).map(data => data.retrieved.kind);
		assert.deepEqual(await kinds([head, unrelated]), ['commit', 'commit']);
		time = 1000;
		await store.answer([miss]);
		assert.deepEqual(await kinds([head, unrelated]), ['revision-not-found', 'commit']);
		await store.answer([miss, head]);
		assert.equal(fetched, 4);
	}
});

test('a later miss supersedes an in-flight HEAD lookup in either completion order', async () => {
	for (const miss of [commitOfCheckoutV4, manifestOfCheckout]) {
		for (const olderFinishesFirst of [true, false]) {
			const lookups = [];
			const store = createRetrievedRemoteDataStore({
				fetch: async url => {
					if (!url.endsWith('/HEAD')) return new Response('', { status: 404 });
					const lookup = Promise.withResolvers();
					lookups.push(lookup);
					return lookup.promise;
				},
				now: () => 0,
			});
			const head = () => store.answer([{ ...commitOfCheckoutV4, gitRef: 'HEAD' }]);
			const earlier = head();
			await store.answer([miss]);
			const current = head();
			assert.equal(lookups.length, 2);
			const finishEarlier = async () => {
				lookups[0].resolve(new Response(COMMIT));
				await earlier;
			};
			if (olderFinishesFirst) await finishEarlier();
			const concurrent = head();
			assert.equal(lookups.length, 2);
			lookups[1].resolve(new Response('', { status: 404 }));
			for (const request of [current, concurrent]) {
				assert.equal((await request)[0].retrieved.kind, 'revision-not-found');
			}
			if (!olderFinishesFirst) await finishEarlier();
			assert.equal((await head())[0].retrieved.kind, 'revision-not-found');
			assert.equal(lookups.length, 2);
		}
	}
});

test('the store retries missing revisions and files after a minute', async () => {
	let time = 0;
	let fetched = 0;
	const store = createRetrievedRemoteDataStore({
		fetch: async () => {
			fetched += 1;
			return new Response('', { status: 404 });
		},
		now: () => time,
	});
	const requests = [commitOfCheckoutV4, manifestOfCheckout];
	await store.answer(requests);
	time = FAILED_RETRIEVAL_IS_REPEATED_AFTER_MILLISECONDS - 1;
	await store.answer(requests);
	assert.equal(fetched, 2);
	time += 1;
	await store.answer(requests);
	assert.equal(fetched, 4);
});
