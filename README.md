<div align="center">

<img src="assets/hero.svg" alt="Vellum — Local-First Knowledge & Task OS" width="100%" />

<p>
  <a href="https://github.com/cokovali10-sketch/Vellum/releases"><img src="https://img.shields.io/github/v/release/cokovali10-sketch/Vellum?style=flat-square&color=10b981" alt="Release" /></a>
  <img src="https://img.shields.io/badge/Rust-2021-orange?style=flat-square&logo=rust" alt="Rust 2021" />
  <img src="https://img.shields.io/badge/dependencies-0-22d3ee?style=flat-square" alt="Zero Dependencies" />
  <img src="https://img.shields.io/badge/crates-10-818cf8?style=flat-square" alt="10 Crates" />
  <img src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" alt="MIT License" />
</p>

</div>

# Vellum v2.3.0

**Local-first Knowledge & Task OS — Notes (Obsidian) + Blocks/Databases (Notion) + Issues/Cycles (Linear) in pure Rust.**

Zero cloud lock-in. Zero external runtime dependencies. Instant offline speed.

## Workspace Architecture (10 Crates)

<div align="center">
  <img src="assets/architecture.svg" alt="Vellum 10-crate zero-dependency Rust architecture" width="100%" />
</div>

- `vellum-core` — Domain types (`Page`, `Block`, `TaskStatus`, `Priority`, `VellumId`, `VellumError`, strict RFC 8259 JSON).
- `vellum-crdt` — Lamport clocks, Vector clocks, `LwwRegister`, `LwwSet`, RGA & causal `OpLog` delta-sync.
- `vellum-markdown` — Bidirectional Markdown + YAML frontmatter + `[[WikiLinks]]` + `#tags` + block parser.
- `vellum-search` — Fast offline BM25 inverted-index search engine.
- `vellum-tasks` — Linear-style issue board, workflow statuses, priorities, Kanban projection (`save_tsv`/`load_tsv` + `sync_all`).
- `vellum-db` — Typed properties, query AST (filter/sort/group), Table/Board/Calendar/Gallery views.
- `vellum-storage` — Atomic, durable local-first Markdown vault + backlink graph (`validate_slug` path-traversal guard).
- `vellum-mcp` — Local stdio MCP server exposing `vellum_search`, `vellum_read`, `vellum_write`, and `vellum_backlinks`.
- `vellum-ui` — Loopback-only (`127.0.0.1`) Glassmorphism UI with split live preview, Kanban, SVG graph, and `Ctrl+K` BM25 search.
- `vellum-cli` — `vellum init`, `new`, `list`, `search`, `backlinks`, `task add|list|move`, `version`.

## Master Roadmap

- [x] **Phase 1 — Foundation:** Multi-crate Rust workspace, CRDT core, Markdown/WikiLinks, BM25 search, Task board, Atomic Vault, CLI.
- [x] **Phase 2 — Database & Relations Engine (`vellum-db`):** Typed properties, query AST (filter/sort/group), Table/Board/Calendar/Gallery views, JSON export.
- [x] **Phase 3 — Real-Time Sync & Collaboration (`vellum-crdt`):** RGA/Sequence CRDT for conflict-free text editing, causal `OpLog`, and delta-sync engine.
- [x] **Phase 4 — Built-in MCP & AI Layer (`vellum-mcp`):** Local stdio MCP server exposing `vellum_search`, `vellum_read`, `vellum_write`, and `vellum_backlinks`.
- [x] **Phase 5 — Glassmorphism Local UI (`vellum-ui`):** Loopback-only (`127.0.0.1`) workspace UI with `Ctrl/Cmd+K` BM25 search, page list, and live backlink panel.
- [x] **Phase 6 — 3-OS CI & Releases:** Automated GitHub Actions CI (`ci.yml`) and 3-OS release binaries (`release.yml`: Windows, Linux, macOS).

## Quick Start

```bash
cargo test --workspace
cargo build --release --workspace
./target/release/vellum init ./my-vault
./target/release/vellum search "roadmap" --vault ./my-vault
```

## License

MIT
