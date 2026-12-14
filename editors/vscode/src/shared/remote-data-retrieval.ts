import {
	createRetrievedRemoteDataStore,
	type FetchFunction,
	type RemoteRequest,
} from '../../../shared/github-remote-retrieval.ts';
import { arrayField, everyParsed, isJsonObject, stringField } from './json-value-reading.ts';

export const RETRIEVE_REMOTE_DATA_METHOD = 'actionlint/retrieveRemoteData';

export type { FetchFunction, RemoteRequest };

function parsedRemoteRequest(value: unknown): RemoteRequest | undefined {
	if (!isJsonObject(value)) return undefined;
	const owner = stringField(value, 'owner');
	const repository = stringField(value, 'repository');
	if (owner === undefined || repository === undefined) return undefined;
	switch (stringField(value, 'kind')) {
		case 'commit-of-revision': {
			const gitRef = stringField(value, 'gitRef');
			return gitRef === undefined ? undefined : { kind: 'commit-of-revision', owner, repository, gitRef };
		}
		case 'text-of-file': {
			const commit = stringField(value, 'commit');
			const path = stringField(value, 'path');
			return commit === undefined || path === undefined
				? undefined
				: { kind: 'text-of-file', owner, repository, commit, path };
		}
		default:
			return undefined;
	}
}

export function parsedRetrieveRemoteDataParams(params: unknown): RemoteRequest[] | undefined {
	const requests = isJsonObject(params) ? arrayField(params, 'requests') : undefined;
	return requests === undefined ? undefined : everyParsed(requests, parsedRemoteRequest);
}

export interface RemoteDataRetrieval {
	answer(params: unknown): Promise<{ readonly retrieved: unknown }>;
}

export class UnreadableRemoteDataRequest extends Error {
	constructor(params: unknown) {
		super(`the server asked for remote data in an unreadable form: ${JSON.stringify(params)}`);
	}
}

export function createRemoteDataRetrieval(fetch: FetchFunction, now: () => number): RemoteDataRetrieval {
	const store = createRetrievedRemoteDataStore({ fetch, now });
	return {
		async answer(params) {
			const requests = parsedRetrieveRemoteDataParams(params);
			if (requests === undefined) throw new UnreadableRemoteDataRequest(params);
			return { retrieved: await store.answer(requests) };
		},
	};
}
