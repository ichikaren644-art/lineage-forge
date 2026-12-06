# LineageForge

**Zero-backend data lineage & discrete math engine.**  
A 100% client-side web app that parses SQL/CSV pipelines, builds a dependency DAG, and computes graph + set-theory metrics — all in your browser via **Rust compiled to WebAssembly**. No server. No paid APIs. Deploys for free on GitHub Pages.

> Drop `.sql` and `.csv` files (or load the built-in sample warehouse) and instantly see lineage, execution stages, cycle detection, blast radius, and column-level data math.

---

## What it solves (real problems)

- **"What breaks if I change this table/column?"** — Click any node to see upstream roots and downstream blast radius with hop distances (BFS).
- **"In what order should these models run?"** — Kahn's topological sort produces deterministic execution stages (left-to-right DAG layout).
- **"Do we have a circular dependency?"** — Tarjan's SCC detects cycles and highlights the exact cycle path in red.
- **"Are these two columns the same join key?"** — Jaccard similarity across CSV columns surfaces undocumented foreign-key relationships.
- **"How big/distinct is this column, cheaply?"** — HyperLogLog estimates cardinality with a known error bound; a Bloom filter answers membership/duplicate questions with a known false-positive rate.
- **"Can I use this without uploading sensitive data?"** — Yes. Everything runs locally in the browser. Files never leave the machine.

---

## Live demo (GitHub Pages)

After the first push to `main` with GitHub Pages enabled (Settings → Pages → Source: **GitHub Actions**), the app will be available at:

`https://<your-username>.github.io/<your-repo>/`

The included GitHub Actions workflow builds the Wasm engine and deploys automatically on every push to `main`.

---

## Architecture

```text
lineage-forge/
├── .github/workflows/deploy.yml   # CI: Rust -> Wasm -> GitHub Pages
├── engine/                        # Rust crate (Wasm)
│   ├── Cargo.toml
│   └── src/
│       ├── lib.rs                 # wasm-bindgen exports (analyze, blast_radius_query)
│       ├── graph.rs               # DAG, Kahn topo sort, Tarjan SCC, BFS blast radius
│       ├── set_math.rs            # Jaccard, Bloom filter, HyperLogLog
│       └── parser.rs              # SQL lineage extractor + CSV profiler
├── web/                           # Static frontend (no framework)
│   ├── index.html                 # IDE-style layout (workspace + canvas + inspector)
│   ├── styles.css                 # Dark, sharp UI
│   ├── app.js                     # Wasm init, file ingestion, DAG canvas, inspector
│   └── samples/                   # 1-click realistic e-commerce warehouse sample
├── build.sh                       # Local build script
└── README.md
```

### Data flow

1. User drops `.sql` / `.csv` files (or loads the sample) in the browser.
2. `web/app.js` reads file contents as text and sends them to the Wasm engine.
3. `engine` parses SQL (CREATE VIEW/TABLE, CTEs, FROM/JOIN) into a directed graph, profiles CSV columns, computes Jaccard/HLL/Bloom metrics, runs Kahn + Tarjan, and returns a JSON-serializable result.
4. The UI renders a topological DAG on an HTML5 canvas and shows metrics in the inspector. Blast radius is queried from the engine on node click.

---

## Discrete math & algorithms (implemented from scratch)

### 1) Directed graph model
- **Nodes**: tables, views, CTEs, CSV sources, dashboards (with columns + source metadata).
- **Edges**: upstream → downstream dependencies (FROM/JOIN), with optional column-level mappings.

### 2) Kahn’s topological sort (execution stages)
Kahn's algorithm repeatedly removes nodes with in-degree 0, producing a layering:

- Stage 0: roots (no dependencies)
- Stage k: nodes whose dependencies are all in stages < k

This yields valid pipeline execution stages and a clean left-to-right DAG layout. If not all nodes can be removed, a cycle exists.

### 3) Tarjan’s Strongly Connected Components (cycle detection)
Tarjan's algorithm finds SCCs in one DFS pass (O(V+E)) using discovery index + lowlink.

A component is a **cycle** if:
- it has size > 1, or
- it is a single node with a self-loop.

The app reports cycle SCCs and extracts a concrete cycle path for highlighting.

### 4) Bidirectional BFS blast radius
From a selected node, we run BFS in both directions:
- **Upstream**: follow incoming edges to find ancestors and root sources.
- **Downstream**: follow outgoing edges to find affected dependents.

Each result includes shortest-path **hop distance** from the selected node.

### 5) Jaccard similarity (join-key suggestion)
For two columns with value sets A and B:

$$
J(A,B) = \frac{|A \cap B|}{|A \cup B|}
$$

- Range: 0 (disjoint) to 1 (identical)
- Used to suggest undocumented join relationships across CSV tables (threshold default: 0.2).

### 6) Bloom filter (membership / duplicate probe)
A Bloom filter is a bit array of `m` bits with `k` hash functions (double hashing):

- Insert: set bits `h1(x)+i*h2(x) mod m`
- Query: "possibly in set" if all k bits set; "definitely not" if any bit is 0

False-positive probability (approx.):

$$
p \approx \left(1 - e^{-kn/m}\right)^k
$$

The inspector reports `m`, `k`, fill ratio, memory, and the theoretical false-positive rate for the observed insert count.

### 7) HyperLogLog (cardinality estimation)
HyperLogLog estimates distinct count by hashing values and tracking the maximum leading-zero rank in `m = 2^p` registers.

- Standard error (typical):

$$
\sigma \approx \frac{1.04}{\sqrt{m}}
$$

The app uses `p = 12` (4096 registers, ~1.625% standard error) and shows the estimate + error bound per column.

---

## Running locally

### Prerequisites
- Rust toolchain (`cargo`, `rustc`)
- `wasm32-unknown-unknown` target
- `wasm-bindgen-cli` (version must match the crate's `wasm-bindgen` version; this repo uses `0.2.130`)

### Build

```bash
# from repo root
rustup target add wasm32-unknown-unknown   # if using rustup
cargo install wasm-bindgen-cli --version 0.2.130

./build.sh
```

Then serve `dist/` with any static server (Wasm must be served over HTTP, not `file://` in most browsers):

```bash
python3 -m http.server -d dist 8080
# open http://localhost:8080
```

### Run tests (engine)

```bash
cd engine
cargo test
```

The test suite covers topological sort, Tarjan SCC/cycle path, BFS blast radius, Jaccard, Bloom filter behavior, HyperLogLog accuracy, and SQL/CSV parsing.

---

## GitHub Pages deployment

The workflow at `.github/workflows/deploy.yml`:
1. Checks out the repo
2. Installs Rust + `wasm32-unknown-unknown`
3. Installs `wasm-bindgen-cli`
4. Builds the Wasm engine
5. Assembles `dist/` and uploads it as a Pages artifact
6. Deploys via `actions/deploy-pages`

### One-time repo setting
In your GitHub repo: **Settings → Pages → Build and deployment → Source: GitHub Actions**.

Then push to `main` and the site will publish automatically.

---

## Sample data

`web/samples/` includes a realistic mini e-commerce warehouse:
- `raw_users.csv`, `raw_orders.csv`, `raw_payments.csv`
- `stg_users.sql`, `stg_orders.sql`, `stg_payments.sql`
- `dim_customers.sql`, `fct_revenue.sql`
- `bad_cycle.sql` (toggleable) to demonstrate Tarjan SCC cycle detection

---

## Limits / notes

- SQL parsing is heuristic (regex/token based), not a full SQL grammar. It handles common warehouse patterns (CREATE VIEW/TABLE, CTEs, FROM/JOIN) reliably but won't understand every dialect edge case.
- All analysis is in-memory in the browser; extremely large files will be limited by browser memory.
- Bloom/HLL are educational but real implementations (double hashing / register ranks) with reported error/FP math.

## License

MIT (add a LICENSE file if you plan to distribute).
