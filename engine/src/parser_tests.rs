#[cfg(test)]
mod tests {
    use super::super::parser::*;
    use super::super::graph::NodeKind;

    #[test]
    fn test_parse_simple_view() {
        let sql = r#"
            CREATE VIEW stg_orders AS
            SELECT id, user_id, amount
            FROM raw_orders;
        "#;
        let (nodes, edges, warnings) = parse_sql(sql, "stg_orders.sql");
        assert!(warnings.is_empty(), "warnings: {:?}", warnings);
        let ids: Vec<String> = nodes.iter().map(|n| n.id.clone()).collect();
        assert!(ids.contains(&"stg_orders".to_string()));
        assert!(ids.contains(&"raw_orders".to_string()));
        let stg = nodes.iter().find(|n| n.id == "stg_orders").unwrap();
        assert_eq!(stg.kind, NodeKind::View);
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].from, "raw_orders");
        assert_eq!(edges[0].to, "stg_orders");
    }

    #[test]
    fn test_parse_join() {
        let sql = r#"
            CREATE VIEW fct_revenue AS
            SELECT o.id, o.amount, u.name
            FROM stg_orders o
            JOIN stg_users u ON o.user_id = u.id;
        "#;
        let (nodes, edges, _) = parse_sql(sql, "fct_revenue.sql");
        let ids: Vec<String> = nodes.iter().map(|n| n.id.clone()).collect();
        assert!(ids.contains(&"stg_orders".to_string()));
        assert!(ids.contains(&"stg_users".to_string()));
        assert!(ids.contains(&"fct_revenue".to_string()));
        assert_eq!(edges.len(), 2);
        let join_edge = edges.iter().find(|e| e.from == "stg_users").unwrap();
        assert_eq!(join_edge.label.as_deref(), Some("JOIN"));
        assert!(!join_edge.column_mappings.is_empty());
        assert_eq!(join_edge.column_mappings[0].from_column, "user_id");
        assert_eq!(join_edge.column_mappings[0].to_column, "id");
    }

    #[test]
    fn test_parse_cte() {
        let sql = r#"
            WITH base AS (
                SELECT * FROM raw_orders
            ),
            filtered AS (
                SELECT * FROM base WHERE amount > 0
            )
            SELECT * FROM filtered;
        "#;
        let (nodes, edges, warnings) = parse_sql(sql, "stg_orders.sql");
        assert!(warnings.is_empty(), "warnings: {:?}", warnings);
        let ids: Vec<String> = nodes.iter().map(|n| n.id.clone()).collect();
        assert!(ids.contains(&"base".to_string()));
        assert!(ids.contains(&"filtered".to_string()));
        assert!(ids.contains(&"raw_orders".to_string()));
        assert!(ids.contains(&"stg_orders".to_string()));
        // raw_orders -> base
        assert!(edges.iter().any(|e| e.from == "raw_orders" && e.to == "base"));
        // base -> filtered
        assert!(edges.iter().any(|e| e.from == "base" && e.to == "filtered"));
        // filtered -> stg_orders (final select)
        assert!(edges.iter().any(|e| e.from == "filtered" && e.to == "stg_orders"));
    }

    #[test]
    fn test_parse_csv_profile() {
        let csv = "id,name,amount\n1,Alice,100\n2,Bob,200\n3,Alice,\n4,Cara,150\n";
        let (profile, sets) = parse_csv_with_sets(csv, "users.csv");
        assert_eq!(profile.row_count, 4);
        assert_eq!(profile.columns.len(), 3);
        assert_eq!(profile.columns[0].name, "id");
        assert_eq!(profile.columns[0].inferred_type, "INT");
        assert_eq!(profile.columns[2].name, "amount");
        assert_eq!(profile.columns[2].null_count, 1);
        assert!(profile.columns[0].distinct_estimate > 0.0);
        assert_eq!(sets.len(), 3);
        // id set should have 4 values
        let id_set = sets.iter().find(|(t,c,_)| t == "users" && c == "id").unwrap();
        assert_eq!(id_set.2.len(), 4);
    }

    #[test]
    fn test_join_suggestions() {
        let csv1 = "user_id,amount\n1,10\n2,20\n3,30\n";
        let csv2 = "id,name\n1,Alice\n2,Bob\n4,Dave\n";
        let (p1, s1) = parse_csv_with_sets(csv1, "orders.csv");
        let (p2, s2) = parse_csv_with_sets(csv2, "users.csv");
        let mut all = s1;
        all.extend(s2);
        let suggestions = compute_join_suggestions_from_sets(&all, 0.1);
        // orders.user_id vs users.id should have Jaccard = 2/4 = 0.5
        let hit = suggestions.iter().find(|s| {
            (s.left_column == "user_id" && s.right_column == "id")
                || (s.left_column == "id" && s.right_column == "user_id")
        });
        assert!(hit.is_some(), "expected join suggestion, got {:?}", suggestions);
        let hit = hit.unwrap();
        assert!((hit.jaccard - 0.5).abs() < 1e-9, "jaccard={}", hit.jaccard);
        let _ = (p1, p2);
    }

    #[test]
    fn test_malformed_sql_no_panic() {
        let sql = "CREATE VIEW broken AS SELECT FROM ;; JOIN ON";
        let (nodes, edges, _warnings) = parse_sql(sql, "broken.sql");
        // Should not panic; may produce partial results
        let _ = (nodes, edges);
    }
}
