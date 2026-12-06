#[cfg(test)]
mod tests {
    use super::super::graph::*;

    fn node(id: &str, kind: NodeKind) -> Node {
        Node { id: id.to_string(), label: id.to_string(), kind, columns: vec![], source: None }
    }

    fn edge(from: &str, to: &str) -> Edge {
        Edge { from: from.to_string(), to: to.to_string(), column_mappings: vec![], label: Some("FROM".to_string()) }
    }

    #[test]
    fn test_topological_sort_dag() {
        let mut g = Graph::new();
        for id in ["a","b","c","d"] { g.add_node(node(id, NodeKind::Table)); }
        g.add_edge(edge("a", "b"));
        g.add_edge(edge("a", "c"));
        g.add_edge(edge("b", "d"));
        g.add_edge(edge("c", "d"));
        let res = g.topological_sort();
        assert!(!res.has_cycle);
        assert!(res.cycle_nodes.is_empty());
        // stage 0 should be [a]
        assert_eq!(res.stages[0], vec!["a".to_string()]);
        // last stage should contain d
        let last = res.stages.last().unwrap();
        assert!(last.contains(&"d".to_string()));
        // verify ordering: a before b/c before d
        let pos = |id: &str| -> usize {
            res.stages.iter().position(|s| s.contains(&id.to_string())).unwrap()
        };
        assert!(pos("a") < pos("b"));
        assert!(pos("a") < pos("c"));
        assert!(pos("b") < pos("d"));
        assert!(pos("c") < pos("d"));
    }

    #[test]
    fn test_topological_sort_cycle() {
        let mut g = Graph::new();
        for id in ["a","b","c"] { g.add_node(node(id, NodeKind::Table)); }
        g.add_edge(edge("a", "b"));
        g.add_edge(edge("b", "c"));
        g.add_edge(edge("c", "a"));
        let res = g.topological_sort();
        assert!(res.has_cycle);
        assert_eq!(res.cycle_nodes.len(), 3);
        assert!(res.stages.is_empty());
    }

    #[test]
    fn test_tarjan_scc_simple_cycle() {
        let mut g = Graph::new();
        for id in ["a","b","c","d"] { g.add_node(node(id, NodeKind::Table)); }
        g.add_edge(edge("a", "b"));
        g.add_edge(edge("b", "c"));
        g.add_edge(edge("c", "b")); // cycle b<->c
        g.add_edge(edge("c", "d"));
        let scc = g.tarjan_scc();
        assert_eq!(scc.cycle_components.len(), 1);
        let mut comp = scc.cycle_components[0].clone();
        comp.sort();
        assert_eq!(comp, vec!["b".to_string(), "c".to_string()]);
    }

    #[test]
    fn test_tarjan_self_loop() {
        let mut g = Graph::new();
        g.add_node(node("a", NodeKind::Table));
        g.add_edge(edge("a", "a"));
        let scc = g.tarjan_scc();
        assert_eq!(scc.cycle_components.len(), 1);
        assert_eq!(scc.cycle_components[0], vec!["a".to_string()]);
    }

    #[test]
    fn test_find_cycle_path() {
        let mut g = Graph::new();
        for id in ["a","b","c"] { g.add_node(node(id, NodeKind::Table)); }
        g.add_edge(edge("a", "b"));
        g.add_edge(edge("b", "c"));
        g.add_edge(edge("c", "a"));
        let path = g.find_cycle_path(&["a".to_string(),"b".to_string(),"c".to_string()]);
        assert!(path.len() >= 2);
        assert_eq!(path.first(), path.last());
        // all in path should be in scc
        for n in &path { assert!(["a","b","c"].contains(&n.as_str())); }
    }

    #[test]
    fn test_blast_radius() {
        let mut g = Graph::new();
        for id in ["raw","stg","fct","dim","dash"] { g.add_node(node(id, NodeKind::Table)); }
        g.add_edge(edge("raw", "stg"));
        g.add_edge(edge("stg", "fct"));
        g.add_edge(edge("dim", "fct"));
        g.add_edge(edge("fct", "dash"));
        let br = compute_blast_radius(&g, "fct", None);
        // upstream should include stg (1), raw (2), dim (1)
        let up_ids: Vec<String> = br.upstream.iter().map(|n| n.id.clone()).collect();
        assert!(up_ids.contains(&"stg".to_string()));
        assert!(up_ids.contains(&"raw".to_string()));
        assert!(up_ids.contains(&"dim".to_string()));
        // downstream should include dash
        let down_ids: Vec<String> = br.downstream.iter().map(|n| n.id.clone()).collect();
        assert_eq!(down_ids, vec!["dash".to_string()]);
        // roots
        assert!(br.upstream_roots.contains(&"raw".to_string()));
        assert!(br.upstream_roots.contains(&"dim".to_string()));
    }
}
