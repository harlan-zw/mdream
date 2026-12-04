# Vision

Mdream converts HTML to Markdown for LLM input with Rust and JavaScript engines and streaming support.

Optimize for conversion speed, low token output, small bundles, and edge runtime compatibility.
Streaming conversion must match one-shot conversion when chunks are joined.
Keep JavaScript formats and plugins tree-shakeable so callers pay only for what they import.
Keep Rust, NAPI, and edge WASM targets aligned on behavior and performance.

## What belongs

- Faster HTML tokenization, lower allocations, and smaller bundle output.
- Accurate GitHub Flavored Markdown conversion for frontmatter, lists, tables, links, and code blocks.
- Minimal-mode token reduction that preserves meaning without dropping essential structure.
- Clean integrations that wrap the core engine without bloating it (CLI, Vite, GitHub Actions, Docker).

## What to reject

- Full DOM dependencies such as `jsdom`, `happy-dom`, or `cheerio`.
- Heavy runtime dependencies or non-tree-shakeable barrels in `packages/mdream`.
- Changes that break streaming parity with one-shot conversion.
- Regressions in hot-loop CPU time, allocations, regex backtracking, or JS/WASM boundary overhead.
- Unrelated LLM hosting, vector storage, or general web-automation frameworks.
