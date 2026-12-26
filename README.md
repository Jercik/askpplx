# askpplx

Query Perplexity from the command line.

Open issues and pull requests on [the Forge](https://code.j4k.dev/j4k-oss/askpplx). The [GitHub mirror](https://github.com/Jercik/askpplx) is read-only.

## Installation

The binaries run on Apple Silicon Macs and on Linux with glibc (x86-64 or arm64). They don't need Node.js.

Download the archive for your platform from [Releases](https://code.j4k.dev/j4k-oss/askpplx/releases).

To verify a Linux archive, save it beside the release's `sha256sums.txt`. In that directory:

- For 3.0.0 and 3.0.1, compare the hash from `sha256sum <archive>` with the hash on the archive's line in `sha256sums.txt`. Ignore the directory in that line. It causes the automatic check to report `no file was verified`.
- For later releases, run `sha256sum --check --ignore-missing sha256sums.txt` and check that your archive is marked `OK`.

Extract `askpplx` to a directory on your `PATH`.

To build from source, check out the release you want and install the Rust toolchain named in its `rust-toolchain.toml`. From the repository root, run:

```sh
cargo install --locked --path .
```

### Homebrew

The [Homebrew formula](https://code.j4k.dev/j4k-oss/homebrew-tools) requires an Apple Silicon Mac running macOS 15 or later. It updates separately after each binary release.

Before switching to Homebrew, remove any global npm installation so you don't have two copies on your `PATH`.

```sh
brew tap j4k-oss/tools https://code.j4k.dev/j4k-oss/homebrew-tools.git
brew trust --formula j4k-oss/tools/askpplx
brew install j4k-oss/tools/askpplx
```

### npm and pnpm

[npm-tools](https://code.j4k.dev/j4k-oss/npm-tools) publishes the release binaries separately as `@j4k-oss/askpplx`. Versions before 3 still need Node.js. The unscoped `askpplx` on npmjs.org is deprecated and gets no updates.

To run once without changing `~/.npmrc` or installing globally:

```bash
npx -y --@j4k-oss:registry=https://code.j4k.dev/api/packages/j4k-oss/npm/ @j4k-oss/askpplx@latest --help
```

For a global npm install, add the following line to `~/.npmrc`. Keep it there so `npm update -g` and `npm outdated -g` use the Forge registry instead of looking for the package on npmjs.org:

```ini
@j4k-oss:registry=https://code.j4k.dev/api/packages/j4k-oss/npm/
```

If you installed the unscoped `askpplx` globally, run `npm uninstall -g askpplx` first. Both packages provide the `askpplx` command, so `npm install -g` would stop with `EEXIST`.

```bash
npm install -g @j4k-oss/askpplx
askpplx --version
```

In a pnpm project, map the scope in `pnpm-workspace.yaml`:

```yaml
registries:
  "@j4k-oss": https://code.j4k.dev/api/packages/j4k-oss/npm/
```

If the version you want is newer than your project’s [minimum release age](https://pnpm.io/settings/dependency-resolution#minimumreleaseage), wait until it qualifies. To select a specific release, append `@<version>` to the package name in the first command. Check the installed version from the project directory:

```bash
pnpm add -D @j4k-oss/askpplx
pnpm exec askpplx --version
```

The commands below assume `askpplx` is on your `PATH`. For a project install, run them from the project directory and replace `askpplx` with `pnpm exec askpplx`.

## Setup

Choose one method. `PERPLEXITY_API_KEY` overrides the stored key even when the variable is empty. In Bash or zsh, the following commands prompt without echoing the key or putting it in your shell history.

For this shell and its child processes:

```bash
printf 'Perplexity API key: ' >&2 && IFS= read -r -s PERPLEXITY_API_KEY && export PERPLEXITY_API_KEY
```

For future sessions, `askpplx config --set-api-key` saves the key as plain text in a JSON file. Run `askpplx config --path` to see the location. Unset `PERPLEXITY_API_KEY` to use the stored key.

Anyone who can inspect the command’s arguments while it runs can see the key. If others have that access, use the shell option above instead. The subshell turns off command tracing with `set +x` so the trace won’t record the key.

```bash
(
  set +x &&
    printf 'Perplexity API key: ' >&2 &&
    IFS= read -r -s key &&
    askpplx config --set-api-key "$key"
)
```

## Models

`askpplx` uses Perplexity's Agent API. Use `-m, --model` to choose a preset or pass an Agent API model ID such as `perplexity/sonar`. Run `askpplx --help` to see the presets and default for your installed version.

The Agent API does not accept legacy Sonar API IDs such as `sonar-reasoning-pro`. See [Perplexity's migration guide](https://docs.perplexity.ai/docs/agent-api/migrate-from-sonar/overview) to choose a replacement.

## Output, retries and exit status

`--show-thinking` writes the model's reasoning to stdout wrapped in `<think>` and `</think>` before the answer, and includes it in the `--json` `text` field. Without it, reasoning is omitted. If the model returns no reasoning, no `<think>` block appears.

Plain output can end with a `Sources:` section even without a thinking block. To extract just the answer, use `--json` without `--show-thinking` and read the `text` field.

When the API reports an incomplete response, `askpplx` still prints what it received, warns on stderr, and adds `incompleteReason` to the `--json` output.

If the connection drops after the API may have received a request, `askpplx` stops rather than sending your prompt again. It can retry a connection setup failure before the first request, but stops if it cannot connect to a redirect target. A temporary HTTP error from either server can trigger a retry from the original URL.

If the API contradicts text it already sent for the same part of an answer, `askpplx` exits with status 1. Text already streamed to stdout stays there.

If the API reports an error mid-stream, `askpplx` prints `Error: <message>` to stderr and exits with status 1.

If the next command in a pipeline closes its input early, `askpplx` exits with status 0 when it detects the broken pipe on stdout. A successful exit doesn't mean the reader received the whole answer.

## Examples

Perplexity receives your prompt. Include only questions and file contents you can share with Perplexity.

Ask a question:

```bash
askpplx "Explain Raft vs Paxos in simple terms"
```

When reading from stdin, `askpplx` limits the prompt to 10 MiB after decoding it as UTF-8. Each replacement character for invalid input counts as three bytes.

Send a source file for a compatibility check:

```bash
askpplx -S "Which React 19 breaking changes affect this code?" < src/app.tsx
```

Send an article through a pipe for a summary:

```bash
cat article.txt | askpplx -S "Summarize this article"
```

Extract the answer text from a JSON response:

```bash
askpplx "Node.js LTS version" --json | jq -r '.text'
```

List unique source URLs, including uncited search results:

```bash
askpplx "Latest TypeScript release notes" --json | jq -r '.sources[].url' | sort -u
```

## Agent Rule

With `askpplx` installed globally, add this rule to your `CLAUDE.md` or `AGENTS.md`:

```markdown
# Rule: Use `askpplx` for Current or Uncertain External Facts

When a task depends on current or uncertain external information, query `askpplx` instead of relying on memory.
Before the first lookup in a session, run `askpplx --help` to check the available options and whether an API key is configured.
Send only information you can share with Perplexity. If the task involves private code, ask about the underlying behavior without including that code.
```
