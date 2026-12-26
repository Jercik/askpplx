# askpplx

Query Perplexity from the command line and write plain text or JSON to stdout.

Open issues and pull requests on [the Forge](https://code.j4k.dev/j4k-oss/askpplx). The GitHub mirror is read-only.

## Installation

Download the archive for your platform from [Releases](https://code.j4k.dev/j4k-oss/askpplx/releases).

To verify a Linux archive, save it beside the release's `sha256sums.txt`, run `sha256sum --check --ignore-missing sha256sums.txt` there and check that your archive is marked `OK`. For version 3.0.1 or earlier, that command reports `no file was verified`. Compare the hash that `sha256sum <archive>` prints with the one on the archive's line in `sha256sums.txt` instead.

Then extract `askpplx` to a directory on your `PATH`. The binaries run on Apple Silicon Macs and on Linux with glibc (x86-64 or arm64). They don't need Node.js.

To build from source, install Rust, check out the release you want, and run:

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

### npm

[npm-tools](https://code.j4k.dev/j4k-oss/npm-tools) publishes the release binaries separately as `@j4k-oss/askpplx`. Check `askpplx --version` after installing: versions before 3 still need Node.js. The unscoped `askpplx` on npmjs.org is deprecated and gets no updates.

Without a registry mapping, `npm` looks on npmjs.org, finds nothing, and fails with a 404, so map the scope to `code.j4k.dev`. Do it once in `~/.npmrc`:

```ini
@j4k-oss:registry=https://code.j4k.dev/api/packages/j4k-oss/npm/
```

The inline flag below is enough for a single `npx` run. Keep the `~/.npmrc` line for global installs: `npm update -g` and `npm outdated -g` read the registry from your configuration, and without the line they look the scoped name up on npmjs.org.

If you installed the unscoped `askpplx` globally, run `npm uninstall -g askpplx` first. Both packages provide the `askpplx` command, so `npm install -g` would stop with `EEXIST`.

```bash
# global
npm install -g --@j4k-oss:registry=https://code.j4k.dev/api/packages/j4k-oss/npm/ @j4k-oss/askpplx

# one-off
npx -y --@j4k-oss:registry=https://code.j4k.dev/api/packages/j4k-oss/npm/ @j4k-oss/askpplx@latest --help
```

In a pnpm project, map the scope to its registry and exempt it from `minimumReleaseAge` in `pnpm-workspace.yaml`, then add the package:

```yaml
registries:
  "@j4k-oss": https://code.j4k.dev/api/packages/j4k-oss/npm/
minimumReleaseAgeExclude:
  - "@j4k-oss/*"
```

```bash
pnpm add -D @j4k-oss/askpplx
```

The examples below run the globally installed `askpplx`.

## Setup

Set `PERPLEXITY_API_KEY` or store your key locally. An environment variable overrides the stored key, even when empty. Run `askpplx config --path` to see the file location.

```bash
# Option 1: Environment variable
export PERPLEXITY_API_KEY="pplx-..."

# Option 2: Store persistently
askpplx config --set-api-key "pplx-..."
```

## Models

`askpplx` uses Perplexity's Agent API. Use `-m, --model` to choose a preset or pass an Agent API model ID such as `perplexity/sonar`. Run `askpplx --help` to see the presets and default for your installed version. Sonar model IDs such as `sonar-reasoning-pro` are no longer accepted.

## Output, retries and exit status

`--show-thinking` writes the model's reasoning to stdout wrapped in `<think>` and `</think>` before the answer, and includes it in the `--json` `text` field. Without it, reasoning is omitted. If the model returns no reasoning, no `<think>` block appears.

Plain output can end with a `Sources:` section even without a thinking block. To extract just the answer, use `--json` without `--show-thinking` and read the `text` field.

When the API reports an incomplete response, `askpplx` still prints what it received, warns on stderr, and adds `incompleteReason` to the `--json` output.

If the connection drops after the API may have received a request, `askpplx` stops rather than sending your prompt again. It can retry a connection setup failure before the first request, but stops if it cannot connect to a redirect target. A temporary HTTP error from either server can trigger a retry from the original URL.

If the API contradicts text it already sent for the same part of an answer, `askpplx` exits with status 1. Text already streamed to stdout stays there.

If the API reports an error mid-stream, `askpplx` prints `Error: <message>` to stderr and exits with status 1.

If the next command in a pipeline closes its input early, `askpplx` exits with status 0 when it detects the broken pipe on stdout. A successful exit doesn't mean the reader received the whole answer.

## Examples

When reading from stdin, `askpplx` limits the prompt to 10 MiB after decoding it as UTF-8. Each replacement character for invalid input counts as three bytes.

```bash
# simple question
askpplx "Explain Raft vs Paxos in simple terms"

# web-enabled search with local context
askpplx "What are breaking changes in React 19 that affect this code? $(cat src/app.tsx)"

# read prompt from stdin (filter style)
cat article.txt | askpplx -S "Summarize this article"

# extract plain text from JSON response
askpplx "Node.js LTS version" --json | jq -r '.text'

# list unique source URLs, including uncited search results
askpplx "Latest TypeScript release notes" --json | jq -r '.sources[].url' | sort -u
```

## Agent Rule

With `askpplx` installed globally, add this rule to your `CLAUDE.md` or `AGENTS.md`:

```markdown
# Rule: Use `askpplx` for Current Facts

At the start of each session, run `askpplx --help` to check CLI availability, available options, and whether an API key is present.
When a task depends on current or uncertain external information, query `askpplx` instead of relying on memory.
```
