# AGENTS.md

## Performance

Performance is critical for this app, we should prefer v8 optimizations over readability. Always use the most performant way to do something, even if it is less readable.

Common things we should try and avoid:
- string comparison
- regex
- duplicate checks that can be extracted into a variable on a state or a node object

## Testing

Always write unit tests for code you generate. Delete old unit tests if the logic is no longer relevant. Do not add unit
tests for trivial functionality that is expected to work, we want to test feature scoped work.

You can run a test using `vitest`.

If there are tests failing that weren't related to your changes, please target specific files using:

- Test again a single file: `vitest <path>`
- Test against a folder: `vitest <dir>`

## Git

Never add files to git or make a commit. This will be done by a human.

## Typechecking

When you finish a task, always run `pnpm typecheck` to ensure that the code is type-safe. If you see any errors, fix them before proceeding.

## Build and validate
Use the [package scripts](package.json), the [mdream package scripts](packages/mdream/package.json), and the [CI workflow](.github/workflows/test.yml) for tests, the NAPI and WASM build, and Rust lint flags. Use the [benchmark guide](bench/README.md) for benchmarks.

## Code Style Guidelines
- Indentation: 2 spaces
- Line endings: LF
- Encoding: UTF-8
- Module system: ES modules with explicit file extensions
- TypeScript target: ESNext, Module: NodeNext
- Use camelCase for variables/functions, PascalCase for interfaces/types
- Error handling: Try/catch with fallbacks and meaningful error messages
- Keep code modular with clear separation of concerns
- Write comprehensive tests for all functionality
- Follow ESLint config based on @antfu/eslint-config

## Project Architecture

This is a pnpm monorepo with two engines and their integrations:
- `crates/core`: The Rust converter. It is also the `mdream` crate on crates.io, with a CLI in `src/bin.rs`.
- `crates/node`: NAPI binding for Node.js. `crates/edge`: WASM binding for edge runtimes and browsers.
- `packages/mdream`: The `mdream` npm package. It wraps the Rust engine (NAPI in Node, WASM elsewhere) and takes declarative options such as `{ minimal: true, frontmatter: true }`. It has no runtime dependencies.
- `packages/js`: Pure JS engine (`@mdream/js`) with hook plugins, the splitter, and llms.txt generation (`@mdream/js/llms-txt`)
- `packages/crawl`: Site-wide crawler for llms.txt generation
- `packages/vite`: Vite plugin integration
- `packages/nuxt`: Nuxt module integration
- `packages/action`: llms.txt generation for CI, run from its npm build

The two engines must produce the same output. Cross-engine parity tests live in `packages/mdream/test/unit/`.

The JS implementation lives in [`packages/js/src/`](packages/js/src/). Use its source for the file map.

### Plugin System
JS hook APIs and examples live in the [JS plugin guide](packages/js/README.md#plugins). The Rust engine uses declarative options.

### Key Concepts
- **Node Types**: ElementNode (HTML elements) and TextNode (text content) with parent/child relationships
- **TAG_* Constants**: Integer IDs in `const.ts` for fast tag lookups without string comparison. Rust uses the same values in `crates/core/src/consts.rs`.
- **Streaming Architecture**: Processes HTML incrementally. A stream joins to the same output as one-shot conversion.
- **Plugin Pipeline**: Each plugin can intercept and transform content at different processing stages
- **Memory Efficiency**: Immediate processing and callback patterns to avoid collecting large data structures
- **CSS Query Selector**: Custom CSS selector implementation in `libs/query-selector.ts` for element matching
- **depthMap**: Uint16Array tracking nesting depth for each tag type (performance optimization)

## Technical Details
- Parser: Manual HTML parsing for performance, doesn't use browser DOM
- Node traversal: Stack-based, non-recursive approach to handle large documents
- Streaming: Chunks content using optimal breakpoints (paragraphs, lines)
- HTML entities: Custom decoder with performance optimizations
- Markdown generation: Tag handlers for each HTML element type accessed via TAG_* constants
- State management: A runtime state object tracks context during conversion
- Tables: Special handling for alignment, colspan, and header formatting
- Lists: Support for nested ordered/unordered lists with proper indentation
- Blockquotes: Handles proper nesting and continuations

## Module Exports & Entry Points

Read the `exports` field of each `package.json` for the current entry points. It is the source of truth.

- `mdream`: `htmlToMarkdown` and `streamHtmlToMarkdown`. Export conditions pick NAPI in Node and WASM in edge runtimes (`workerd`, `edge-light`).
- `@mdream/js`: `.` (Markdown), `/text`, `/html`, `/clean`, `/plugins`, `/preset/minimal`, `/splitter`, `/parse`, `/negotiate`, `/llms-txt`

## CLI and Testing

### CLI Usage (packages/mdream/)
- Entry: `node ./bin/mdream.mjs` (also via `mdream` when installed globally)
- Processes HTML from stdin, outputs Markdown to stdout
- Test with live sites: `curl -s https://example.com | node ./bin/mdream.mjs --origin https://example.com`
- Options: run `node ./bin/mdream.mjs --help`. `@mdream/js` has the same CLI as `mdream-js`.

### Testing Strategy
- `packages/js/test/unit/`: JS engine tests (parser, streaming, splitter, options, `libs/` query selector)
- `packages/mdream/test/unit/`: Rust engine and cross-engine parity tests, organized by feature:
  - `nodes/` - HTML element conversion tests
  - `plugins/` - plugin functionality tests
  - `templates/` - real-world site template tests (NASA, HackerNews, Wikipedia, etc.)
  - `preset/` - preset configuration tests
  - `streaming/` - stream and one-shot equivalence
- `packages/mdream/test/integration/`: end-to-end and browser tests
- `packages/mdream/test/fixtures/`: real HTML from GitHub and Wikipedia
- `crates/core/tests/`: Rust conversion tests
- Add tests for a new plugin in `packages/mdream/test/unit/plugins/`
- Run specific test categories: `pnpm test packages/mdream/test/unit/plugins/`

## Important Instruction Reminders
Do what has been asked; nothing more, nothing less.
NEVER create files unless they're absolutely necessary for achieving your goal.
ALWAYS prefer editing an existing file to creating a new one.
NEVER proactively create documentation files (*.md) or README files. Only create documentation files if explicitly requested by the User.

<!-- skilld -->
Before modifying code, evaluate each installed skill against the current task.
For each skill, determine YES/NO relevance and invoke all YES skills before proceeding.
<!-- /skilld -->
