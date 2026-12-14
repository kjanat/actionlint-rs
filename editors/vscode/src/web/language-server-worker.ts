import { startLanguageServerWorker } from '../shared/language-server-worker-startup.ts';

startLanguageServerWorker({
	post: message => globalThis.postMessage(message),
	onMessage: listener => globalThis.addEventListener('message', event => listener(event.data)),
});
