# Vellum

**Local-first Knowledge & Task OS — Notes (Obsidian) + Blocks/Databases (Notion) + Issues/Cycles (Linear) in pure Rust.**

Zero cloud lock-in. Zero external runtime dependencies. Instant offline speed.

## Workspace Architecture (7 Crates — Phase 1 Complete)

- `vellum-core` — Domain types (`Page`, `Block`, `TaskStatus`, `Priority`, `VellumId`, `VellumError`).
- `vellum-crdt` — Lamport clocks, Vector clocks, `LwwRegister`, `LwwSet` (strong eventual consistency).
- `vellum-markdown` — Bidirectional Markdown + YAML frontmatter + `[[WikiLinks]]` + `#tags` + block parser.
- `vellum-search` — Fast offline BM25 inverted-index search engine.
- `vellum-tasks` — Linear-style issue board, workflow statuses, priorities, Kanban projection.
- `vellum-storage` — Atomic, durable local-first Markdown vault + backlink graph.
- `vellum-cli` — `vellum init`, `new`, `list`, `search`, `backlinks`, `version`.

## Master Roadmap

- [x] **Phase 1 — Foundation:** Multi-crate Rust workspace, CRDT core, Markdown/WikiLinks, BM25 search, Task board, Atomic Vault, CLI.
- [x] **Phase 2 — Database & Relations Engine (`vellum-db`):** Typed properties, query AST (filter/sort/group), Table/Board/Calendar/Gallery views, JSON export.
- [x] **Phase 3 — Real-Time Sync & Collaboration (`vellum-crdt`):** RGA/Sequence CRDT for conflict-free text editing, causal `OpLog`, and delta-sync engine.
- [x] **Phase 4 — Built-in MCP & AI Layer (`vellum-mcp`):** Local stdio MCP server exposing `vellum_search`, `vellum_read`, `vellum_write`, and `vellum_backlinks`.
- [ ] **Phase 5 — Flagship Glassmorphism Desktop UI:** Slash-command block editor, `Cmd+K` palette, interactive Kanban & backlink graph.
- [ ] **Phase 6 — Scale & Ecosystem:** 100k-note benchmarks, Obsidian/Notion importers, 3-OS release binaries.

## Quick Start

```bash
cargo test --workspace
cargo build --release --workspace
./target/release/vellum init ./my-vault
./target/release/vellum search "roadmap" --vault ./my-vault
```

## License

MIT
