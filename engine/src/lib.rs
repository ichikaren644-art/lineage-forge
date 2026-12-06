pub mod graph;
pub mod parser;
pub mod set_math;

#[cfg(test)]
#[path = "graph_tests.rs"]
mod graph_tests;
#[cfg(test)]
#[path = "set_math_tests.rs"]
mod set_math_tests;
#[cfg(test)]
#[path = "parser_tests.rs"]
mod parser_tests;

use graph::{compute_blast_radius, Graph, Node, NodeKind};
use parser::{
    compute_join_suggestions_from_sets, csv_profile_to_node, parse_csv_with_sets, parse_sql, GraphExport,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputFile {
    pub name: String,
    pub content: String,
    /// "sql" or "csv" (inferred from name if missing)
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzeRequest {
    pub files: Vec<InputFile>,
    /// Jaccard threshold for join suggestions (default 0.2)
    pub jaccard_threshold: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyzeResponse {
    pub graph: GraphExport,
    pub topo: graph::TopoResult,
    pub scc: SccSummary,
    pub csv_profiles: Vec<parser::CsvProfile>,
    pub join_suggestions: Vec<parser::JoinSuggestion>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SccSummary {
    pub components: Vec<Vec<String>>,
    pub cycle_components: Vec<Vec<String>>,
    pub cycle_paths: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlastRadiusRequest {
    pub graph: GraphExport,
    pub target: String,
    pub column: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorResponse {
    pub error: String,
}

fn infer_kind(name: &str, kind: &Option<String>) -> String {
    if let Some(k) = kind {
        let kl = k.to_lowercase();
        if kl == "sql" || kl == "csv" {
            return kl;
        }
    }
    let lower = name.to_lowercase();
    if lower.ends_with(".sql") {
        "sql".to_string()
    } else if lower.ends_with(".csv") {
        "csv".to_string()
    } else {
        "unknown".to_string()
    }
}

pub fn analyze_files(request: AnalyzeRequest) -> Result<AnalyzeResponse, String> {
    let mut g = Graph::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut csv_profiles: Vec<parser::CsvProfile> = Vec::new();
    let mut all_sets: Vec<(String, String, HashSet<String>)> = Vec::new();

    for file in &request.files {
        let kind = infer_kind(&file.name, &file.kind);
        match kind.as_str() {
            "sql" => {
                let (nodes, edges, mut w) = parse_sql(&file.content, &file.name);
                warnings.append(&mut w);
                for n in nodes {
                    g.add_node(n);
                }
                for e in edges {
                    g.add_edge(e);
                }
            }
            "csv" => {
                let (profile, sets) = parse_csv_with_sets(&file.content, &file.name);
                warnings.extend(profile.parse_warnings.clone());
                let node = csv_profile_to_node(&profile);
                g.add_node(node);
                csv_profiles.push(profile);
                all_sets.extend(sets);
            }
            _ => {
                warnings.push(format!("Skipped unsupported file: {}", file.name));
            }
        }
    }

    // Reconcile: if a CSV node exists and a SQL node referenced it as Unknown, upgrade kind
    let mut merged_nodes: Vec<Node> = g.nodes.values().cloned().collect();
    let mut by_id: std::collections::HashMap<String, Node> = std::collections::HashMap::new();
    for n in merged_nodes.drain(..) {
        if let Some(existing) = by_id.get(&n.id) {
            let mut merged = existing.clone();
            if existing.kind == NodeKind::Unknown && n.kind != NodeKind::Unknown {
                merged.kind = n.kind.clone();
            }
            if merged.columns.is_empty() && !n.columns.is_empty() {
                merged.columns = n.columns.clone();
            }
            if merged.source.is_none() && n.source.is_some() {
                merged.source = n.source.clone();
            }
            if existing.kind == NodeKind::Unknown && n.kind != NodeKind::Unknown {
                merged.label = n.label.clone();
            }
            by_id.insert(n.id.clone(), merged);
        } else {
            by_id.insert(n.id.clone(), n);
        }
    }
    g.nodes = by_id;
    g.rebuild_adjacency();

    let topo = g.topological_sort();
    let scc = g.tarjan_scc();
    let mut cycle_paths: Vec<Vec<String>> = Vec::new();
    for comp in &scc.cycle_components {
        let path = g.find_cycle_path(comp);
        if !path.is_empty() {
            cycle_paths.push(path);
        }
    }

    let threshold = request.jaccard_threshold.unwrap_or(0.2);
    let join_suggestions = compute_join_suggestions_from_sets(&all_sets, threshold);

    let graph_export = GraphExport::from(&g);
    Ok(AnalyzeResponse {
        graph: graph_export,
        topo,
        scc: SccSummary {
            components: scc.components,
            cycle_components: scc.cycle_components,
            cycle_paths,
        },
        csv_profiles,
        join_suggestions,
        warnings,
    })
}

pub fn blast_radius(request: BlastRadiusRequest) -> Result<graph::BlastRadiusResult, String> {
    let mut g = request.graph.into_graph();
    g.rebuild_adjacency();
    if !g.nodes.contains_key(&request.target) {
        return Err(format!("Target node '{}' not found in graph", request.target));
    }
    Ok(compute_blast_radius(&g, &request.target, request.column.as_deref()))
}

// ---- WASM bindings ----
#[cfg(target_arch = "wasm32")]
mod wasm_api {
    use super::*;
    use wasm_bindgen::prelude::*;

    fn to_js<T: Serialize>(value: &T) -> Result<JsValue, JsValue> {
        serde_wasm_bindgen::to_value(value).map_err(|e| JsValue::from_str(&format!("serialization error: {}", e)))
    }

    fn from_js<T: for<'de> Deserialize<'de>>(value: JsValue) -> Result<T, JsValue> {
        serde_wasm_bindgen::from_value(value).map_err(|e| JsValue::from_str(&format!("deserialization error: {}", e)))
    }

    #[wasm_bindgen]
    pub fn analyze(input: JsValue) -> Result<JsValue, JsValue> {
        let req: AnalyzeRequest = from_js(input)?;
        let res = analyze_files(req).map_err(|e| JsValue::from_str(&e))?;
        to_js(&res)
    }

    #[wasm_bindgen]
    pub fn blast_radius_query(input: JsValue) -> Result<JsValue, JsValue> {
        let req: BlastRadiusRequest = from_js(input)?;
        let res = super::blast_radius(req).map_err(|e| JsValue::from_str(&e))?;
        to_js(&res)
    }

    #[wasm_bindgen]
    pub fn health() -> String {
        "ok".to_string()
    }
}

#[cfg(target_arch = "wasm32")]
pub use wasm_api::*;
