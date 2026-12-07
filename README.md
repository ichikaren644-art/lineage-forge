# LineageForge

Zero-backend SQL/CSV data lineage and DAG analysis in the browser (Rust + WebAssembly).

- **Live demo:** https://ichikaren644-art.github.io/lineage-forge/
- **Source:** https://github.com/ichikaren644-art/lineage-forge

LineageForge parses `.sql` and `.csv` files locally in your browser, builds a dependency graph, and computes graph/set-math metrics (topological stages, cycle detection, blast radius, Jaccard join suggestions). No server, no uploads.

![LineageForge graph view (built-in sample warehouse DAG)](docs/images/lineageforge-graph.png)

## Features

- **Local-only analysis:** files are read in the browser; analysis runs in WebAssembly (no backend).
- **SQL lineage parsing (heuristic):** extracts dependencies from common `CREATE VIEW/TABLE ... AS SELECT ...`, CTE (`WITH`), and `FROM`/`JOIN` patterns.
- **CSV profiling:** reads CSV headers/rows and computes column-level stats.
- **DAG execution stages:** Kahn's topological sort layers nodes into deterministic stages.
- **Cycle detection:** Tarjan SCC finds cyclic components; the UI highlights cycle nodes/edges.
- **Blast radius (upstream/downstream):** BFS from a selected node shows ancestors/dependents with hop distance.
- **Join-key suggestions:** Jaccard similarity across CSV columns (default threshold 0.2) surfaces potential join keys.
- **Column math:** HyperLogLog cardinality estimate (with reported standard error) and Bloom filter membership/FP math.
- **Sample warehouse:** one-click sample (`web/samples/`) including an optional broken-cycle demo (`bad_cycle.sql`).

## How it works

1. The browser reads dropped/selected `.sql` and `.csv` files as text (or loads the built-in sample from `web/samples/`).
2. `web/app.js` passes file contents to the Rust/Wasm engine (`engine/`, exposed via `wasm-bindgen`).
3. The engine parses SQL/CSV into a directed graph and computes metrics:
   - **Kahn's algorithm** for topological layering (execution stages) and cycle presence.
   - **Tarjan's SCC** (strongly connected components) for cycle detection.
   - **BFS** (both directions) for upstream/downstream blast radius and hop distances.
   - **Jaccard similarity** for CSV column overlap: `J(A,B) = |A ∩ B| / |A ∪ B|`.
   - **HyperLogLog / Bloom filter** for column cardinality/membership estimates (with reported error/FP math).
4. The UI renders the DAG on an HTML canvas and shows node/column details in the inspector.

## Run locally

### Prerequisites
- Rust toolchain (`cargo`, `rustc`)
- `wasm32-unknown-unknown` target
- `wasm-bindgen-cli` **0.2.130** (must match the crate's `wasm-bindgen` version)

### Build (regenerates `dist/`)

```bash
# from repo root
rustup target add wasm32-unknown-unknown   # if using rustup
cargo install wasm-bindgen-cli --version 0.2.130

./build.sh
```

`build.sh` compiles `engine/` for `wasm32-unknown-unknown` (release), runs `wasm-bindgen` into `web/pkg/`, then assembles `dist/` from `web/`.

Serve `dist/` over HTTP (Wasm is not reliably loadable from `file://`):

```bash
python3 -m http.server -d dist 8080
# open http://localhost:8080
```

### Build + regenerate GitHub Pages (`docs/`)

This repo's GitHub Pages site is served from **`main` / `docs`** (not GitHub Actions, not `dist/`).

Exact command used to regenerate `docs/` from `web/` (after building):

```bash
# from repo root
WASM_BINDGEN=~/.cargo/bin/wasm-bindgen bash build.sh
cp -r dist/* docs/
touch docs/.nojekyll
```

Notes (verified in this repo):
- `build.sh` uses `${WASM_BINDGEN:-wasm-bindgen}` for the CLI path.
- The UI cache-bust query (`web/index.html` loads `./app.js?v=...`) should be bumped when UI JS changes; keep `web/` and `docs/` in sync.

## Tests (engine)

```bash
cd engine
cargo test
```

Engine unit tests cover topological sort, Tarjan SCC/cycle path, BFS blast radius, Jaccard, Bloom filter behavior, HyperLogLog accuracy, and SQL/CSV parsing.

## GitHub Pages deployment (current)

- **Live URL:** https://ichikaren644-art.github.io/lineage-forge/
- **Source:** `main` branch, `/docs` folder (GitHub Pages "legacy" build).
- The repo also contains `.github/workflows/deploy.yml` (a Pages Actions workflow), but Pages is currently configured to serve from `docs/` as above.

## Limitations

- **SQL parsing is regex/heuristic-based, not a full SQL grammar.** It targets common warehouse-style patterns and can miss or misread edge cases. Examples of what it can miss:
  - Dialect-specific syntax (vendor functions/procedural SQL, exotic quoting/identifiers).
  - Complex/nested subqueries, `UNION`/set operations, or heavily parenthesized expressions beyond the handled patterns.
  - `SELECT *` / implicit column lineage (column-level mappings are inferred only for simple `expr AS alias` patterns).
  - Some CTE forms/layouts and edge cases in name resolution (quoted identifiers, unusual formatting).
  - Non-`CREATE VIEW/TABLE ... AS SELECT` DDL/DML (e.g., `MERGE`, `INSERT ... SELECT`, temp-table workflows) may not be recognized.
- **In-memory browser analysis:** very large files are limited by browser memory/performance.
- **Estimates are approximate by design:** HyperLogLog/Bloom values are probabilistic (the UI reports the error/FP math).

## Project layout

```text
lineage-forge/
├── engine/                  # Rust crate compiled to Wasm (graph, parser, set math)
├── web/                     # Source static frontend + samples
├── dist/                    # Local build output (generated)
├── docs/                    # GitHub Pages site (served from main/docs)
├── build.sh                 # Builds wasm + assembles dist/
└── README.md
```

## License

MIT (see `LICENSE`).
