# actionlint for VS Code

This extension checks GitHub Actions workflows, action manifests and
actionlint configuration files with actionlint-rs. It shows the findings as
problems, offers their fixes as quick fixes, explains the rule of a finding on
hover, and renames environment variables.

It runs in every VS Code extension host: the desktop, a remote host over SSH,
in a container or in WSL, and the browser on vscode.dev and github.dev.

## Language servers

The extension starts one of two language servers.

**The native server** is the `actionlint lsp` command of actionlint-rs. The
extension looks for it in this order:

1. the `actionlint.server.path` setting,
2. a binary bundled with the extension in `server/actionlint`,
3. `actionlint` in each directory of `PATH`.

It runs `actionlint --version` on each candidate and takes the first one that
prints a single version line. The Go actionlint prints its build on more lines,
and the extension passes over it.

**The WebAssembly server** is the same language server compiled to WebAssembly.
It runs in a worker: a Web Worker in the browser and a worker thread in a
Node.js extension host. The extension sends it the workspace files it reads:
workflows in `.github/workflows`, `action.yml` and `action.yaml` files,
Dockerfiles and `.github/actionlint.*` configuration files outside
`node_modules`. It answers the requests of the server for remote actions and
reusable workflows from api.github.com and raw.githubusercontent.com.

The extension starts the WebAssembly server in these cases:

- the web extension host,
- an untrusted workspace,
- a workspace on a virtual file system,
- no actionlint-rs binary in the lookup,
- a native server that fails to start.

| Feature                      | Native server                                   | WebAssembly server                                     |
| ---------------------------- | ----------------------------------------------- | ------------------------------------------------------ |
| Plugins                      | runs the configured plugins                     | names each configured plugin in an analysis note       |
| Git                          | reads file modes and ignore rules with `git`    | has no file modes and skips `node_modules` only        |
| Remote actions and workflows | fetches them, with `GH_TOKEN` or `GITHUB_TOKEN` | fetches them through the extension, without a token    |
| Cache of remote data         | on disk in the platform cache directory         | in memory, a failed request is repeated after a minute |
| Files it reads               | the file system of the workspace                | the files the extension sends and the open editors     |
| `ACTIONLINT_CONFIG`          | chooses the configuration file                  | has no effect                                          |

## Analysis notes

When an analysis leaves parts out, such as a remote action it could not fetch
or a plugin it cannot run, the status bar item `actionlint` shows a warning
sign and the number of notes. Click it to list the notes and go to their
places.

## Settings

| Setting                   | Effect                                                                                    |
| ------------------------- | ----------------------------------------------------------------------------------------- |
| `actionlint.server.path`  | Absolute path to the `actionlint` binary. A workspace can set it only when it is trusted. |
| `actionlint.trace.server` | `off`, `messages` or `verbose`: traces the language server messages in the output.        |

## Commands

- **actionlint: Restart Language Server**
- **actionlint: Show Output**
- **actionlint: Show Analysis Notes**

## Untrusted workspaces

In an untrusted workspace the extension runs the WebAssembly server. It starts
no program, ignores `actionlint.server.path` from the workspace settings and
runs no plugins. When you trust the workspace, it restarts with the native
server.

## Development

`mise run test:vscode` builds the WebAssembly package and the extension, runs
the unit tests, and runs one integration test in each extension host. The
integration tests download VS Code, and the Node.js host test runs under
`xvfb-run`.
