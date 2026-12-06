use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

pub type NodeId = String;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NodeKind {
    Table,
    View,
    Csv,
    Dashboard,
    Cte,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    pub id: NodeId,
    pub label: String,
    pub kind: NodeKind,
    /// Optional column names known for this node (e.g. CSV headers or parsed SQL columns).
    pub columns: Vec<String>,
    /// Source file name if known.
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Edge {
    pub from: NodeId,
    pub to: NodeId,
    /// Optional column-level mapping metadata, e.g. "user_id -> customer_id".
    pub column_mappings: Vec<ColumnMapping>,
    /// Free-form label (e.g. "FROM", "JOIN").
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ColumnMapping {
    pub from_column: String,
    pub to_column: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Graph {
    pub nodes: HashMap<NodeId, Node>,
    pub edges: Vec<Edge>,
    /// adjacency: from -> list of edge indices
    #[serde(skip)]
    adj_out: HashMap<NodeId, Vec<usize>>,
    /// adjacency: to -> list of edge indices
    #[serde(skip)]
    adj_in: HashMap<NodeId, Vec<usize>>,
}

impl Graph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_node(&mut self, node: Node) {
        let id = node.id.clone();
        self.nodes.entry(id.clone()).or_insert(node);
        self.adj_out.entry(id.clone()).or_default();
        self.adj_in.entry(id).or_default();
    }

    pub fn add_edge(&mut self, edge: Edge) {
        // Ensure endpoints exist as unknown nodes if not already present.
        if !self.nodes.contains_key(&edge.from) {
            self.add_node(Node {
                id: edge.from.clone(),
                label: edge.from.clone(),
                kind: NodeKind::Unknown,
                columns: vec![],
                source: None,
            });
        }
        if !self.nodes.contains_key(&edge.to) {
            self.add_node(Node {
                id: edge.to.clone(),
                label: edge.to.clone(),
                kind: NodeKind::Unknown,
                columns: vec![],
                source: None,
            });
        }
        let idx = self.edges.len();
        let from = edge.from.clone();
        let to = edge.to.clone();
        self.edges.push(edge);
        self.adj_out.entry(from).or_default().push(idx);
        self.adj_in.entry(to).or_default().push(idx);
    }

    /// Rebuild adjacency maps (used after deserialization).
    pub fn rebuild_adjacency(&mut self) {
        self.adj_out.clear();
        self.adj_in.clear();
        for id in self.nodes.keys() {
            self.adj_out.entry(id.clone()).or_default();
            self.adj_in.entry(id.clone()).or_default();
        }
        for (idx, edge) in self.edges.iter().enumerate() {
            self.adj_out.entry(edge.from.clone()).or_default().push(idx);
            self.adj_in.entry(edge.to.clone()).or_default().push(idx);
        }
    }

    pub fn node_ids(&self) -> Vec<NodeId> {
        let mut ids: Vec<NodeId> = self.nodes.keys().cloned().collect();
        ids.sort();
        ids
    }

    pub fn out_neighbors(&self, id: &str) -> Vec<NodeId> {
        self.adj_out
            .get(id)
            .map(|idxs| idxs.iter().map(|&i| self.edges[i].to.clone()).collect())
            .unwrap_or_default()
    }

    pub fn in_neighbors(&self, id: &str) -> Vec<NodeId> {
        self.adj_in
            .get(id)
            .map(|idxs| idxs.iter().map(|&i| self.edges[i].from.clone()).collect())
            .unwrap_or_default()
    }

    pub fn in_degree(&self, id: &str) -> usize {
        self.adj_in.get(id).map(|v| v.len()).unwrap_or(0)
    }

    pub fn out_degree(&self, id: &str) -> usize {
        self.adj_out.get(id).map(|v| v.len()).unwrap_or(0)
    }

    /// Kahn's topological sort. Returns (stages, has_cycle).
    /// Stages are layers: stage 0 contains nodes with in-degree 0 (after considering only
    /// edges within the graph). Nodes in the same stage can run in parallel.
    /// If a cycle exists, nodes in the cycle are omitted from stages and has_cycle is true.
    pub fn topological_sort(&self) -> TopoResult {
        let mut in_deg: HashMap<NodeId, usize> = HashMap::new();
        for id in self.nodes.keys() {
            in_deg.insert(id.clone(), 0);
        }
        for edge in &self.edges {
            if self.nodes.contains_key(&edge.from) && self.nodes.contains_key(&edge.to) {
                *in_deg.entry(edge.to.clone()).or_insert(0) += 1;
            }
        }

        // Deterministic initial queue: sort ids
        let mut current: Vec<NodeId> = in_deg
            .iter()
            .filter(|(_, &d)| d == 0)
            .map(|(id, _)| id.clone())
            .collect();
        current.sort();

        let mut stages: Vec<Vec<NodeId>> = Vec::new();
        let mut visited_count: usize = 0;
        let mut in_deg_mut = in_deg.clone();

        while !current.is_empty() {
            stages.push(current.clone());
            visited_count += current.len();
            let mut next: Vec<NodeId> = Vec::new();
            for id in &current {
                if let Some(edge_idxs) = self.adj_out.get(id) {
                    // collect neighbors, dedupe per stage emission
                    let mut neighs: Vec<NodeId> = edge_idxs
                        .iter()
                        .map(|&i| self.edges[i].to.clone())
                        .collect();
                    neighs.sort();
                    neighs.dedup();
                    for n in neighs {
                        if let Some(d) = in_deg_mut.get_mut(&n) {
                            *d -= 1;
                            if *d == 0 {
                                next.push(n);
                            }
                        }
                    }
                }
            }
            next.sort();
            next.dedup();
            current = next;
        }

        let has_cycle = visited_count != self.nodes.len();
        // Nodes not in any stage are in cycles (or unreachable due to cycle).
        let mut staged: HashSet<NodeId> = HashSet::new();
        for stage in &stages {
            for id in stage {
                staged.insert(id.clone());
            }
        }
        let mut cycle_nodes: Vec<NodeId> = self
            .nodes
            .keys()
            .filter(|id| !staged.contains(*id))
            .cloned()
            .collect();
        cycle_nodes.sort();

        TopoResult {
            stages,
            has_cycle,
            cycle_nodes,
        }
    }

    /// Tarjan's SCC. Returns all SCCs and a list of cycle SCCs (size > 1 or self-loop).
    pub fn tarjan_scc(&self) -> SccResult {
        let mut index_counter: usize = 0;
        let mut stack: Vec<NodeId> = Vec::new();
        let mut on_stack: HashSet<NodeId> = HashSet::new();
        let mut indices: HashMap<NodeId, usize> = HashMap::new();
        let mut lowlink: HashMap<NodeId, usize> = HashMap::new();
        let mut components: Vec<Vec<NodeId>> = Vec::new();

        let mut ids = self.node_ids();

        fn strongconnect(
            v: &NodeId,
            graph: &Graph,
            index_counter: &mut usize,
            stack: &mut Vec<NodeId>,
            on_stack: &mut HashSet<NodeId>,
            indices: &mut HashMap<NodeId, usize>,
            lowlink: &mut HashMap<NodeId, usize>,
            components: &mut Vec<Vec<NodeId>>,
        ) {
            indices.insert(v.clone(), *index_counter);
            lowlink.insert(v.clone(), *index_counter);
            *index_counter += 1;
            stack.push(v.clone());
            on_stack.insert(v.clone());

            // Gather neighbors (deduped, sorted for determinism)
            let mut neighs = graph.out_neighbors(v);
            neighs.sort();
            neighs.dedup();
            for w in neighs {
                if !indices.contains_key(&w) {
                    strongconnect(&w, graph, index_counter, stack, on_stack, indices, lowlink, components);
                    let low_w = *lowlink.get(&w).unwrap_or(&0);
                    let low_v = *lowlink.get(v).unwrap_or(&0);
                    if low_w < low_v {
                        lowlink.insert(v.clone(), low_w);
                    }
                } else if on_stack.contains(&w) {
                    let idx_w = *indices.get(&w).unwrap_or(&0);
                    let low_v = *lowlink.get(v).unwrap_or(&0);
                    if idx_w < low_v {
                        lowlink.insert(v.clone(), idx_w);
                    }
                }
            }

            let low_v = *lowlink.get(v).unwrap_or(&0);
            let idx_v = *indices.get(v).unwrap_or(&0);
            if low_v == idx_v {
                let mut component: Vec<NodeId> = Vec::new();
                loop {
                    let w = stack.pop().unwrap();
                    on_stack.remove(&w);
                    component.push(w.clone());
                    if &w == v {
                        break;
                    }
                }
                component.sort();
                components.push(component);
            }
        }

        for v in &ids {
            if !indices.contains_key(v) {
                strongconnect(
                    v,
                    self,
                    &mut index_counter,
                    &mut stack,
                    &mut on_stack,
                    &mut indices,
                    &mut lowlink,
                    &mut components,
                );
            }
        }

        // Identify cycle components: size > 1 or self-loop
        let mut cycle_components: Vec<Vec<NodeId>> = Vec::new();
        for comp in &components {
            let is_cycle = if comp.len() > 1 {
                true
            } else {
                let id = &comp[0];
                self.out_neighbors(id).iter().any(|n| n == id)
            };
            if is_cycle {
                cycle_components.push(comp.clone());
            }
        }

        // Sort components for determinism
        components.sort_by(|a, b| a.first().cmp(&b.first()));
        cycle_components.sort_by(|a, b| a.first().cmp(&b.first()));

        SccResult {
            components,
            cycle_components,
        }
    }

    /// Find a concrete cycle path for a set of nodes known to be in a cycle (SCC).
    /// Returns a path like [a, b, c, a] if found, else empty.
    pub fn find_cycle_path(&self, scc: &[NodeId]) -> Vec<NodeId> {
        if scc.is_empty() {
            return vec![];
        }
        let scc_set: HashSet<&NodeId> = scc.iter().collect();
        // self-loop case
        if scc.len() == 1 {
            let id = &scc[0];
            if self.out_neighbors(id).iter().any(|n| n == id) {
                return vec![id.clone(), id.clone()];
            }
            return vec![];
        }
        // DFS to find a back-edge within SCC
        let start = &scc[0];
        let mut parent: HashMap<NodeId, NodeId> = HashMap::new();
        let mut stack: Vec<(NodeId, usize)> = Vec::new(); // (node, neighbor_index)
        let mut visited: HashSet<NodeId> = HashSet::new();
        let mut order: HashMap<NodeId, usize> = HashMap::new();
        let mut counter: usize = 0;

        stack.push((start.clone(), 0));
        visited.insert(start.clone());
        order.insert(start.clone(), counter);
        counter += 1;

        // Build adjacency within SCC
        let mut adj: HashMap<NodeId, Vec<NodeId>> = HashMap::new();
        for n in scc {
            let mut neighs: Vec<NodeId> = self
                .out_neighbors(n)
                .into_iter()
                .filter(|m| scc_set.contains(m))
                .collect();
            neighs.sort();
            neighs.dedup();
            adj.insert(n.clone(), neighs);
        }
        let mut dfs_stack: Vec<NodeId> = vec![start.clone()];
        let mut visited2: HashSet<NodeId> = HashSet::new();
        let mut on_path: HashSet<NodeId> = HashSet::new();
        let mut path: Vec<NodeId> = Vec::new();
        let mut neigh_idx: HashMap<NodeId, usize> = HashMap::new();

        visited2.insert(start.clone());
        on_path.insert(start.clone());
        path.push(start.clone());
        neigh_idx.insert(start.clone(), 0);

        while !path.is_empty() {
            let v = path.last().unwrap().clone();
            let idx = *neigh_idx.get(&v).unwrap_or(&0);
            let neighs = adj.get(&v).cloned().unwrap_or_default();
            if idx < neighs.len() {
                neigh_idx.insert(v.clone(), idx + 1);
                let w = neighs[idx].clone();
                if !visited2.contains(&w) {
                    visited2.insert(w.clone());
                    on_path.insert(w.clone());
                    path.push(w.clone());
                    neigh_idx.insert(w.clone(), 0);
                } else if on_path.contains(&w) {
                    // Found cycle: extract path from w to end, then append w
                    let pos = path.iter().position(|x| x == &w).unwrap();
                    let mut cycle: Vec<NodeId> = path[pos..].to_vec();
                    cycle.push(w.clone());
                    return cycle;
                }
                // else cross/forward edge within SCC, ignore
            } else {
                // backtrack
                on_path.remove(&v);
                path.pop();
            }
        }

        // Fallback: if DFS from start didn't find cycle (shouldn't happen for SCC>1), try other starts
        for s in scc.iter().skip(1) {
            let mut visited2: HashSet<NodeId> = HashSet::new();
            let mut on_path: HashSet<NodeId> = HashSet::new();
            let mut path: Vec<NodeId> = Vec::new();
            let mut neigh_idx: HashMap<NodeId, usize> = HashMap::new();
            visited2.insert(s.clone());
            on_path.insert(s.clone());
            path.push(s.clone());
            neigh_idx.insert(s.clone(), 0);
            while !path.is_empty() {
                let v = path.last().unwrap().clone();
                let idx = *neigh_idx.get(&v).unwrap_or(&0);
                let neighs = adj.get(&v).cloned().unwrap_or_default();
                if idx < neighs.len() {
                    neigh_idx.insert(v.clone(), idx + 1);
                    let w = neighs[idx].clone();
                    if !visited2.contains(&w) {
                        visited2.insert(w.clone());
                        on_path.insert(w.clone());
                        path.push(w.clone());
                        neigh_idx.insert(w.clone(), 0);
                    } else if on_path.contains(&w) {
                        let pos = path.iter().position(|x| x == &w).unwrap();
                        let mut cycle: Vec<NodeId> = path[pos..].to_vec();
                        cycle.push(w.clone());
                        return cycle;
                    }
                } else {
                    on_path.remove(&v);
                    path.pop();
                }
            }
        }

        // Last resort: return the SCC as a loop
        let mut fallback = scc.to_vec();
        if let Some(first) = fallback.first().cloned() {
            fallback.push(first);
        }
        fallback
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TopoResult {
    pub stages: Vec<Vec<NodeId>>,
    pub has_cycle: bool,
    pub cycle_nodes: Vec<NodeId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SccResult {
    pub components: Vec<Vec<NodeId>>,
    pub cycle_components: Vec<Vec<NodeId>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlastRadiusNode {
    pub id: NodeId,
    pub distance: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlastRadiusResult {
    pub target: NodeId,
    pub target_column: Option<String>,
    /// Upstream nodes (ancestors) with shortest-path hop distance from target (moving upstream).
    pub upstream: Vec<BlastRadiusNode>,
    /// Downstream nodes (descendants) with shortest-path hop distance from target.
    pub downstream: Vec<BlastRadiusNode>,
    /// Upstream root sources (in-degree 0 among upstream closure, or global in-degree 0).
    pub upstream_roots: Vec<NodeId>,
}

/// Compute bidirectional blast radius from a node.
/// If `column` is provided, we filter traversal to edges whose column_mappings touch the column
/// (on the appropriate side). If no edges match the column filter, we fall back to node-level.
pub fn compute_blast_radius(graph: &Graph, target: &str, column: Option<&str>) -> BlastRadiusResult {
    let target_id = target.to_string();
    let mut upstream = bfs_direction(graph, &target_id, column, Direction::Upstream);
    let mut downstream = bfs_direction(graph, &target_id, column, Direction::Downstream);

    // Sort deterministically
    upstream.sort_by(|a, b| a.distance.cmp(&b.distance).then(a.id.cmp(&b.id)));
    downstream.sort_by(|a, b| a.distance.cmp(&b.distance).then(a.id.cmp(&b.id)));

    // Upstream roots: nodes in upstream set with in-degree 0 in the original graph OR no upstream parents in result
    let upstream_ids: HashSet<NodeId> = upstream.iter().map(|n| n.id.clone()).collect();
    let mut upstream_roots: Vec<NodeId> = upstream
        .iter()
        .filter(|n| {
            let parents = graph.in_neighbors(&n.id);
            // root if no parents at all, or none of its parents are in the upstream set
            parents.is_empty() || parents.iter().all(|p| !upstream_ids.contains(p) && p != &target_id)
        })
        .map(|n| n.id.clone())
        .collect();
    // Also consider the target itself if it has no parents
    if graph.in_neighbors(&target_id).is_empty() {
        // target is a root; include it only if caller wants, but spec says "upstream root sources" - target qualifies
        if !upstream_roots.contains(&target_id) {
            // don't push target as upstream root unless it's meaningful; keep roots as sources
        }
    }
    upstream_roots.sort();
    upstream_roots.dedup();

    BlastRadiusResult {
        target: target_id,
        target_column: column.map(|s| s.to_string()),
        upstream,
        downstream,
        upstream_roots,
    }
}

#[derive(Clone, Copy)]
enum Direction {
    Upstream,
    Downstream,
}

fn edge_matches_column(edge: &Edge, column: &str, dir: Direction) -> bool {
    if edge.column_mappings.is_empty() {
        // No column metadata: treat as node-level edge (matches when doing node-level traversal)
        return true;
    }
    match dir {
        Direction::Upstream => edge
            .column_mappings
            .iter()
            .any(|m| m.to_column == column || m.from_column == column),
        Direction::Downstream => edge
            .column_mappings
            .iter()
            .any(|m| m.from_column == column || m.to_column == column),
    }
}

fn bfs_direction(graph: &Graph, start: &str, column: Option<&str>, dir: Direction) -> Vec<BlastRadiusNode> {
    let mut visited: HashMap<NodeId, usize> = HashMap::new();
    let mut queue: VecDeque<(NodeId, usize)> = VecDeque::new();
    visited.insert(start.to_string(), 0);
    queue.push_back((start.to_string(), 0));

    // If column filtering yields nothing at all, fall back to node-level traversal.
    let use_column = if let Some(col) = column {
        let has_match = match dir {
            Direction::Upstream => graph
                .adj_in
                .get(start)
                .map(|idxs| idxs.iter().any(|&i| edge_matches_column(&graph.edges[i], col, dir)))
                .unwrap_or(false),
            Direction::Downstream => graph
                .adj_out
                .get(start)
                .map(|idxs| idxs.iter().any(|&i| edge_matches_column(&graph.edges[i], col, dir)))
                .unwrap_or(false),
        };
        // Also check any edge touching start in that direction across the graph
        has_match
    } else {
        false
    };

    while let Some((current, dist)) = queue.pop_front() {
        let edge_idxs: Vec<usize> = match dir {
            Direction::Upstream => graph.adj_in.get(&current).cloned().unwrap_or_default(),
            Direction::Downstream => graph.adj_out.get(&current).cloned().unwrap_or_default(),
        };
        for idx in edge_idxs {
            let edge = &graph.edges[idx];
            if use_column {
                if let Some(col) = column {
                    if !edge_matches_column(edge, col, dir) {
                        // For column-specific traversal, also allow edges with no column metadata
                        // only if they are the only way? No - be strict when metadata exists.
                        // But if the edge has no mappings, treat as structural connection.
                        if !edge.column_mappings.is_empty() {
                            continue;
                        }
                    }
                }
            }
            let next = match dir {
                Direction::Upstream => edge.from.clone(),
                Direction::Downstream => edge.to.clone(),
            };
            if !visited.contains_key(&next) {
                visited.insert(next.clone(), dist + 1);
                queue.push_back((next, dist + 1));
            }
        }
    }

    visited
        .into_iter()
        .filter(|(id, dist)| id != start && *dist > 0)
        .map(|(id, distance)| BlastRadiusNode { id, distance })
        .collect()
}
