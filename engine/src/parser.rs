use crate::graph::{ColumnMapping, Edge, Graph, Node, NodeKind};
use crate::set_math::{jaccard_similarity, BloomFilter, BloomReport, HyperLogLog, HllReport};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CsvProfile {
    pub file_name: String,
    pub row_count: usize,
    pub columns: Vec<ColumnProfile>,
    pub parse_warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnProfile {
    pub name: String,
    pub inferred_type: String,
    pub null_count: usize,
    pub null_rate: f64,
    pub distinct_estimate: f64,
    pub distinct_exact: usize,
    pub sample_values: Vec<String>,
    pub hll: HllReport,
    pub bloom: BloomReport,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinSuggestion {
    pub left_table: String,
    pub left_column: String,
    pub right_table: String,
    pub right_column: String,
    pub jaccard: f64,
    pub left_distinct: usize,
    pub right_distinct: usize,
    pub intersection_size: usize,
    pub union_size: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParseResult {
    pub graph: GraphExport,
    pub csv_profiles: Vec<CsvProfile>,
    pub join_suggestions: Vec<JoinSuggestion>,
    pub warnings: Vec<String>,
}

/// A serializable snapshot of the graph (adjacency rebuilt on load).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GraphExport {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

impl From<&Graph> for GraphExport {
    fn from(g: &Graph) -> Self {
        let mut nodes: Vec<Node> = g.nodes.values().cloned().collect();
        nodes.sort_by(|a, b| a.id.cmp(&b.id));
        let mut edges = g.edges.clone();
        edges.sort_by(|a, b| a.from.cmp(&b.from).then(a.to.cmp(&b.to)).then(a.label.cmp(&b.label)));
        GraphExport { nodes, edges }
    }
}

impl GraphExport {
    pub fn into_graph(self) -> Graph {
        let mut g = Graph::new();
        for n in self.nodes {
            g.add_node(n);
        }
        for e in self.edges {
            g.add_edge(e);
        }
        g.rebuild_adjacency();
        g
    }
}

/// Parse a single SQL source into graph nodes/edges.
/// Handles CREATE TABLE/VIEW, CTEs (WITH ... AS), FROM/JOIN references.
pub fn parse_sql(sql: &str, source_name: &str) -> (Vec<Node>, Vec<Edge>, Vec<String>) {
    let mut nodes: Vec<Node> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    let cleaned = strip_sql_comments(sql);
    let statements = split_statements(&cleaned);

    for stmt in statements {
        let stmt_trim = stmt.trim();
        if stmt_trim.is_empty() {
            continue;
        }
        let upper = stmt_trim.to_uppercase();
        if upper.starts_with("CREATE TABLE") || upper.starts_with("CREATE OR REPLACE TABLE") {
            if let Some((name, cols)) = parse_create_table(stmt_trim) {
                let id = normalize_id(&name);
                nodes.push(Node {
                    id: id.clone(),
                    label: name.clone(),
                    kind: NodeKind::Table,
                    columns: cols,
                    source: Some(source_name.to_string()),
                });
                // Also parse any AS SELECT body for dependencies
                if let Some(body) = extract_as_select_after_name(stmt_trim, "TABLE") {
                    let (deps, dep_edges, mut w) = extract_dependencies(&body, &id);
                    for dep in deps {
                        // ensure dep node placeholder exists
                        nodes.push(Node {
                            id: dep.clone(),
                            label: dep.clone(),
                            kind: NodeKind::Unknown,
                            columns: vec![],
                            source: None,
                        });
                    }
                    edges.extend(dep_edges);
                    warnings.append(&mut w);
                }
            } else {
                warnings.push(format!("[{}] Could not parse CREATE TABLE statement", source_name));
            }
        } else if upper.starts_with("CREATE VIEW") || upper.starts_with("CREATE OR REPLACE VIEW") {
            if let Some((name, body)) = parse_create_view(stmt_trim) {
                let id = normalize_id(&name);
                nodes.push(Node {
                    id: id.clone(),
                    label: name.clone(),
                    kind: NodeKind::View,
                    columns: vec![],
                    source: Some(source_name.to_string()),
                });
                let (deps, dep_edges, mut w) = extract_dependencies(&body, &id);
                for dep in deps {
                    nodes.push(Node {
                        id: dep.clone(),
                        label: dep.clone(),
                        kind: NodeKind::Unknown,
                        columns: vec![],
                        source: None,
                    });
                }
                edges.extend(dep_edges);
                warnings.append(&mut w);
            } else {
                warnings.push(format!("[{}] Could not parse CREATE VIEW statement", source_name));
            }
        } else if upper.starts_with("WITH") {
            // Standalone CTE query (e.g. a model defined as WITH ... SELECT)
            // Try to infer target name from source file
            let target = source_name_to_model(source_name);
            let target_id = normalize_id(&target);
            nodes.push(Node {
                id: target_id.clone(),
                label: target.clone(),
                kind: NodeKind::View,
                columns: vec![],
                source: Some(source_name.to_string()),
            });
            let (cte_nodes, cte_edges, mut w) = parse_ctes(stmt_trim, &target_id, source_name);
            nodes.extend(cte_nodes);
            edges.extend(cte_edges);
            warnings.append(&mut w);
            // Also extract dependencies from the final SELECT
            if let Some(final_select) = extract_final_select_after_ctes(stmt_trim) {
                let (deps, dep_edges, mut w2) = extract_dependencies(&final_select, &target_id);
                for dep in deps {
                    nodes.push(Node {
                        id: dep.clone(),
                        label: dep.clone(),
                        kind: NodeKind::Unknown,
                        columns: vec![],
                        source: None,
                    });
                }
                edges.extend(dep_edges);
                warnings.append(&mut w2);
            }
        } else if upper.starts_with("SELECT") {
            // Bare select - infer target from filename
            let target = source_name_to_model(source_name);
            let target_id = normalize_id(&target);
            nodes.push(Node {
                id: target_id.clone(),
                label: target.clone(),
                kind: NodeKind::View,
                columns: vec![],
                source: Some(source_name.to_string()),
            });
            let (deps, dep_edges, mut w) = extract_dependencies(stmt_trim, &target_id);
            for dep in deps {
                nodes.push(Node {
                    id: dep.clone(),
                    label: dep.clone(),
                    kind: NodeKind::Unknown,
                    columns: vec![],
                    source: None,
                });
            }
            edges.extend(dep_edges);
            warnings.append(&mut w);
        }
    }

    // Dedup nodes by id (keep first with most info)
    let mut seen: HashMap<String, Node> = HashMap::new();
    for n in nodes {
        if let Some(existing) = seen.get(&n.id) {
            // prefer non-unknown kind and richer columns
            let better = (existing.kind == NodeKind::Unknown && n.kind != NodeKind::Unknown)
                || (n.columns.len() > existing.columns.len())
                || (existing.source.is_none() && n.source.is_some());
            if better {
                // merge columns
                let mut merged = n.clone();
                if merged.columns.is_empty() {
                    merged.columns = existing.columns.clone();
                }
                if merged.source.is_none() {
                    merged.source = existing.source.clone();
                }
                seen.insert(n.id.clone(), merged);
            }
        } else {
            seen.insert(n.id.clone(), n);
        }
    }
    let mut deduped_nodes: Vec<Node> = seen.into_values().collect();
    deduped_nodes.sort_by(|a, b| a.id.cmp(&b.id));

    // Dedup edges
    let mut edge_seen: HashSet<String> = HashSet::new();
    let mut deduped_edges: Vec<Edge> = Vec::new();
    for e in edges {
        let key = format!("{}|{}|{}", e.from, e.to, e.label.clone().unwrap_or_default());
        if edge_seen.insert(key) {
            deduped_edges.push(e);
        }
    }

    (deduped_nodes, deduped_edges, warnings)
}

fn source_name_to_model(source_name: &str) -> String {
    let base = source_name
        .rsplit('/')
        .next()
        .unwrap_or(source_name)
        .rsplit('\\')
        .next()
        .unwrap_or(source_name);
    let lower = base.to_lowercase();
    if lower.ends_with(".sql") || lower.ends_with(".csv") {
        return base[..base.len() - 4].to_string();
    }
    base.to_string()
}

fn normalize_id(name: &str) -> String {
    name.trim()
        .trim_matches('`')
        .trim_matches('"')
        .trim_matches('[')
        .trim_matches(']')
        .to_lowercase()
}

fn strip_sql_comments(sql: &str) -> String {
    let mut out = String::new();
    let mut chars = sql.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;
    while let Some(c) = chars.next() {
        if in_single {
            out.push(c);
            if c == '\'' {
                in_single = false;
            }
            continue;
        }
        if in_double {
            out.push(c);
            if c == '"' {
                in_double = false;
            }
            continue;
        }
        if c == '\'' {
            in_single = true;
            out.push(c);
            continue;
        }
        if c == '"' {
            in_double = true;
            out.push(c);
            continue;
        }
        if c == '-' {
            if let Some(&'-') = chars.peek() {
                chars.next();
                // skip to end of line
                while let Some(&nc) = chars.peek() {
                    chars.next();
                    if nc == '\n' {
                        out.push('\n');
                        break;
                    }
                }
                continue;
            }
        }
        if c == '/' {
            if let Some(&'*') = chars.peek() {
                chars.next();
                // skip until */
                let mut prev = ' ';
                while let Some(nc) = chars.next() {
                    if prev == '*' && nc == '/' {
                        break;
                    }
                    prev = nc;
                }
                out.push(' ');
                continue;
            }
        }
        out.push(c);
    }
    out
}

fn split_statements(sql: &str) -> Vec<String> {
    // Split on semicolons not inside parens/quotes (quotes already handled by comment strip but be safe)
    let mut stmts = Vec::new();
    let mut current = String::new();
    let mut depth: i32 = 0;
    let mut in_single = false;
    for c in sql.chars() {
        match c {
            '\'' if !in_single => {
                in_single = true;
                current.push(c);
            }
            '\'' if in_single => {
                in_single = false;
                current.push(c);
            }
            '(' if !in_single => {
                depth += 1;
                current.push(c);
            }
            ')' if !in_single => {
                depth -= 1;
                current.push(c);
            }
            ';' if !in_single && depth == 0 => {
                let t = current.trim().to_string();
                if !t.is_empty() {
                    stmts.push(t);
                }
                current.clear();
            }
            _ => current.push(c),
        }
    }
    let t = current.trim().to_string();
    if !t.is_empty() {
        stmts.push(t);
    }
    stmts
}

fn parse_create_table(stmt: &str) -> Option<(String, Vec<String>)> {
    // CREATE [OR REPLACE] TABLE name (cols...) [AS SELECT ...]
    let upper = stmt.to_uppercase();
    let idx = upper.find("TABLE")?;
    let rest = stmt[idx + 5..].trim();
    // name is next token
    let name = take_identifier(rest)?;
    // extract columns if parenthesized
    let mut cols: Vec<String> = Vec::new();
    if let Some(paren_start) = rest.find('(') {
        // but only if it's before AS SELECT
        let as_pos = upper.find(" AS ").unwrap_or(usize::MAX);
        let paren_abs = stmt.len() - rest.len() + paren_start;
        if paren_abs < as_pos {
            if let Some(inner) = extract_balanced_parens(&rest[paren_start..]) {
                cols = parse_column_defs(&inner);
            }
        }
    }
    Some((name, cols))
}

fn find_keyword(haystack_upper: &str, keyword: &str) -> Option<usize> {
    // Find keyword with word boundaries
    let bytes = haystack_upper.as_bytes();
    let kw = keyword.as_bytes();
    if kw.len() > bytes.len() { return None; }
    let mut i = 0;
    while i + kw.len() <= bytes.len() {
        if &bytes[i..i+kw.len()] == kw {
            let before_ok = i == 0 || !((bytes[i-1] as char).is_alphanumeric() || bytes[i-1] == b'_');
            let after_ok = i + kw.len() == bytes.len() || !((bytes[i+kw.len()] as char).is_alphanumeric() || bytes[i+kw.len()] == b'_');
            if before_ok && after_ok {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn parse_create_view(stmt: &str) -> Option<(String, String)> {
    let upper = stmt.to_uppercase();
    let idx = find_keyword(&upper, "VIEW")?;
    let rest = stmt[idx + 4..].trim();
    let name = take_identifier(rest)?;
    // find AS
    let upper_rest = rest.to_uppercase();
    let as_idx = find_keyword(&upper_rest, "AS")?;
    let body = rest[as_idx + 2..].trim().to_string();
    Some((name, body))
}

fn extract_as_select_after_name(stmt: &str, object_kw: &str) -> Option<String> {
    let upper = stmt.to_uppercase();
    let kw_idx = find_keyword(&upper, object_kw)?;
    let rest = &stmt[kw_idx + object_kw.len()..];
    let rest_trim = rest.trim_start();
    // skip identifier
    let mut i = 0;
    let bytes = rest_trim.as_bytes();
    if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'`' || bytes[i] == b'[') {
        let endq = if bytes[i] == b'[' { b']' } else { bytes[i] };
        i += 1;
        while i < bytes.len() && bytes[i] != endq { i += 1; }
        if i < bytes.len() { i += 1; }
    } else {
        while i < bytes.len() {
            let c = bytes[i] as char;
            if c.is_alphanumeric() || c == '_' || c == '.' || c == '$' { i += 1; } else { break; }
        }
    }
    let mut after_name = &rest_trim[i..];
    // skip optional column definition parens for CREATE TABLE t (...) AS SELECT
    let after_trim = after_name.trim_start();
    if after_trim.starts_with('(') {
        // only skip if this is followed eventually by AS SELECT/WITH
        // find matching paren
        let mut depth: i32 = 0;
        let mut in_single = false;
        let mut end_idx: Option<usize> = None;
        for (ci, ch) in after_trim.char_indices() {
            if ch == '\'' { in_single = !in_single; continue; }
            if in_single { continue; }
            if ch == '(' { depth += 1; }
            if ch == ')' { depth -= 1; if depth == 0 { end_idx = Some(ci + ch.len_utf8()); break; } }
        }
        if let Some(ei) = end_idx {
            after_name = &after_trim[ei..];
        } else {
            after_name = after_trim;
        }
    } else {
        after_name = after_trim;
    }
    let upper_after = after_name.to_uppercase();
    let as_idx = find_keyword(&upper_after, "AS")?;
    let body = after_name[as_idx + 2..].trim();
    let upper_body = body.to_uppercase();
    if upper_body.starts_with("SELECT") || upper_body.starts_with("WITH") {
        Some(body.to_string())
    } else {
        None
    }
}

fn extract_as_select(stmt: &str) -> Option<String> {
    // fallback: find first AS followed by SELECT/WITH
    let upper = stmt.to_uppercase();
    let mut search_from = 0;
    while let Some(rel) = find_keyword(&upper[search_from..], "AS") {
        let as_idx = search_from + rel;
        let body = stmt[as_idx + 2..].trim();
        let upper_body = body.to_uppercase();
        if upper_body.starts_with("SELECT") || upper_body.starts_with("WITH") {
            return Some(body.to_string());
        }
        search_from = as_idx + 2;
    }
    None
}

fn take_identifier(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let mut chars = s.chars().peekable();
    // handle quoted identifiers
    if let Some(&c) = chars.peek() {
        if c == '"' || c == '`' || c == '[' {
            let end = match c {
                '[' => ']',
                other => other,
            };
            chars.next();
            let mut ident = String::new();
            while let Some(ch) = chars.next() {
                if ch == end {
                    break;
                }
                ident.push(ch);
            }
            if ident.is_empty() { return None; }
            return Some(ident);
        }
    }
    let mut ident = String::new();
    while let Some(&c) = chars.peek() {
        if c.is_alphanumeric() || c == '_' || c == '.' || c == '$' {
            ident.push(c);
            chars.next();
        } else {
            break;
        }
    }
    if ident.is_empty() || is_keyword(&ident) {
        None
    } else {
        // take last segment for schema.table
        let simple = ident.rsplit('.').next().unwrap_or(&ident).to_string();
        Some(simple)
    }
}

fn is_keyword(s: &str) -> bool {
    matches!(
        s.to_uppercase().as_str(),
        "SELECT" | "FROM" | "WHERE" | "JOIN" | "LEFT" | "RIGHT" | "INNER" | "OUTER"
            | "ON" | "AS" | "WITH" | "CREATE" | "TABLE" | "VIEW" | "AND" | "OR" | "NOT"
            | "IN" | "EXISTS" | "GROUP" | "ORDER" | "BY" | "LIMIT" | "UNION" | "ALL"
            | "DISTINCT" | "CASE" | "WHEN" | "THEN" | "ELSE" | "END" | "NULL" | "TRUE"
            | "FALSE" | "HAVING" | "LATERAL" | "CROSS"
    )
}

fn extract_balanced_parens(s: &str) -> Option<String> {
    let mut chars = s.chars();
    let mut depth: i32 = 0;
    let mut started = false;
    let mut out = String::new();
    let mut in_single = false;
    for c in chars {
        if c == '\'' && !started {
            // shouldn't happen before paren
        }
        if c == '\'' {
            in_single = !in_single;
            if started { out.push(c); }
            continue;
        }
        if in_single {
            if started { out.push(c); }
            continue;
        }
        if c == '(' {
            depth += 1;
            if started {
                out.push(c);
            }
            started = true;
            continue;
        }
        if c == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(out);
            }
            out.push(c);
            continue;
        }
        if started {
            out.push(c);
        }
    }
    None
}

fn parse_column_defs(inner: &str) -> Vec<String> {
    // Split top-level commas
    let mut cols = Vec::new();
    let mut depth: i32 = 0;
    let mut in_single = false;
    let mut current = String::new();
    for c in inner.chars() {
        match c {
            '\'' => { in_single = !in_single; current.push(c); }
            '(' if !in_single => { depth += 1; current.push(c); }
            ')' if !in_single => { depth -= 1; current.push(c); }
            ',' if !in_single && depth == 0 => {
                if let Some(name) = extract_col_name(current.trim()) {
                    cols.push(name);
                }
                current.clear();
            }
            _ => current.push(c),
        }
    }
    if let Some(name) = extract_col_name(current.trim()) {
        cols.push(name);
    }
    cols
}

fn extract_col_name(def: &str) -> Option<String> {
    let def = def.trim();
    if def.is_empty() { return None; }
    let upper = def.to_uppercase();
    // Skip constraints
    if upper.starts_with("PRIMARY KEY") || upper.starts_with("FOREIGN KEY")
        || upper.starts_with("CONSTRAINT") || upper.starts_with("UNIQUE")
        || upper.starts_with("CHECK") || upper.starts_with("INDEX") {
        return None;
    }
    take_identifier(def)
}

/// Extract table dependencies from a SELECT/WITH body. Returns (dep_names, edges, warnings).
fn extract_dependencies(sql: &str, target_id: &str) -> (Vec<String>, Vec<Edge>, Vec<String>) {
    let mut deps: Vec<String> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let warnings: Vec<String> = Vec::new();

    // Find FROM and JOIN references
    let refs = find_table_refs(sql);
    for r in refs {
        let dep_id = normalize_id(&r.name);
        if dep_id.is_empty() || dep_id == target_id {
            continue;
        }
        deps.push(dep_id.clone());
        let mut mappings: Vec<ColumnMapping> = Vec::new();
        if let Some((left, right)) = r.join_on {
            mappings.push(ColumnMapping {
                from_column: left.clone(),
                to_column: right.clone(),
            });
            // also add reversed? no, keep as from_col -> to_col in terms of source->target semantic
        }
        edges.push(Edge {
            from: dep_id.clone(),
            to: target_id.to_string(),
            column_mappings: mappings,
            label: Some(r.kind),
        });
    }

    // Dedup deps
    deps.sort();
    deps.dedup();
    (deps, edges, warnings)
}

#[derive(Debug, Clone)]
struct TableRef {
    name: String,
    kind: String, // FROM, JOIN, LEFT JOIN, etc.
    join_on: Option<(String, String)>,
}

fn find_table_refs(sql: &str) -> Vec<TableRef> {
    let mut refs: Vec<TableRef> = Vec::new();
    let tokens = tokenize_sql(sql);
    let upper_tokens: Vec<String> = tokens.iter().map(|t| t.to_uppercase()).collect();

    let mut i = 0;
    while i < tokens.len() {
        let tok = upper_tokens[i].as_str();
        let is_from = tok == "FROM";
        let is_join = tok == "JOIN";
        // Handle LEFT/RIGHT/INNER/OUTER/CROSS JOIN
        let is_prefixed_join = (tok == "LEFT" || tok == "RIGHT" || tok == "INNER" || tok == "OUTER" || tok == "CROSS" || tok == "FULL")
            && i + 1 < tokens.len()
            && (upper_tokens[i + 1] == "JOIN" || (upper_tokens[i + 1] == "OUTER" && i + 2 < tokens.len() && upper_tokens[i + 2] == "JOIN"));

        if is_from || is_join || is_prefixed_join {
            let kind = if is_from {
                "FROM".to_string()
            } else if is_join {
                "JOIN".to_string()
            } else {
                // collect prefix up to JOIN
                let mut k = upper_tokens[i].clone();
                let mut j = i + 1;
                while j < tokens.len() && upper_tokens[j] != "JOIN" {
                    k.push(' ');
                    k.push_str(&upper_tokens[j]);
                    j += 1;
                }
                k.push_str(" JOIN");
                k
            };
            // advance to token after JOIN/FROM
            let mut j = i + 1;
            if is_prefixed_join {
                while j < tokens.len() && upper_tokens[j] != "JOIN" {
                    j += 1;
                }
                j += 1; // past JOIN
            }
            // skip whitespace-like tokens already handled by tokenizer; take next identifier
            if j < tokens.len() {
                // skip if next is '(' (subquery)
                if tokens[j] == "(" {
                    i = j + 1;
                    continue;
                }
                let name = tokens[j].clone();
                if !is_keyword(&name) && name != "(" && name != ")" {
                    // skip optional alias: next token that is not a keyword/join/on/where/group/order/limit/comma/)/;
                    let mut k = j + 1;
                    // optional AS
                    if k < tokens.len() && upper_tokens[k] == "AS" {
                        k += 2; // skip AS alias
                    } else if k < tokens.len() && !is_clause_keyword(&upper_tokens[k]) && tokens[k] != "(" && tokens[k] != ")" && tokens[k] != "," {
                        // could be alias
                        k += 1;
                    }
                    // look for ON ... = ...
                    let mut join_on: Option<(String, String)> = None;
                    if k < tokens.len() && upper_tokens[k] == "ON" {
                        join_on = parse_join_condition(&tokens, &upper_tokens, k + 1);
                    }
                    refs.push(TableRef {
                        name: name.trim_matches('`').trim_matches('"').to_string(),
                        kind,
                        join_on,
                    });
                    i = k;
                    continue;
                }
            }
        }
        i += 1;
    }
    refs
}

fn is_clause_keyword(tok: &str) -> bool {
    matches!(
        tok,
        "WHERE" | "GROUP" | "ORDER" | "LIMIT" | "HAVING" | "UNION" | "JOIN"
            | "LEFT" | "RIGHT" | "INNER" | "OUTER" | "CROSS" | "FULL" | "ON"
            | "AND" | "OR" | "WHEN" | "THEN" | "ELSE" | "END" | "SELECT" | "FROM"
            | "AS" | "WITH"
    )
}

fn parse_join_condition(tokens: &[String], upper: &[String], start: usize) -> Option<(String, String)> {
    // Very simple: look for `ident = ident` pattern
    let mut i = start;
    let mut left: Option<String> = None;
    let mut seen_eq = false;
    while i < tokens.len() {
        let u = upper[i].as_str();
        if u == "JOIN" || u == "LEFT" || u == "RIGHT" || u == "INNER" || u == "OUTER"
            || u == "WHERE" || u == "GROUP" || u == "ORDER" || u == "LIMIT" || u == "HAVING"
            || u == "UNION" || u == ")" {
            break;
        }
        if tokens[i] == "=" {
            seen_eq = true;
            i += 1;
            continue;
        }
        if !seen_eq && left.is_none() && tokens[i] != "(" && tokens[i] != ")" {
            // take identifier (maybe table.col)
            let cand = tokens[i].clone();
            if !is_keyword(&cand) {
                left = Some(cand);
            }
        } else if seen_eq && left.is_some() {
            let cand = tokens[i].clone();
            if !is_keyword(&cand) && cand != "(" && cand != ")" {
                let l = left.unwrap();
                let lcol = l.rsplit('.').next().unwrap_or(&l).to_string();
                let rcol = cand.rsplit('.').next().unwrap_or(&cand).to_string();
                return Some((lcol, rcol));
            }
        }
        i += 1;
    }
    None
}

fn tokenize_sql(sql: &str) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut chars = sql.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        if c == '(' || c == ')' || c == ',' || c == ';' || c == '=' {
            tokens.push(c.to_string());
            chars.next();
            continue;
        }
        if c == '\'' || c == '"' || c == '`' {
            let quote = c;
            chars.next();
            let mut s = String::new();
            while let Some(&ch) = chars.peek() {
                chars.next();
                if ch == quote {
                    break;
                }
                s.push(ch);
            }
            tokens.push(s);
            continue;
        }
        // identifier or number or dot-qualified
        let mut s = String::new();
        while let Some(&ch) = chars.peek() {
            if ch.is_alphanumeric() || ch == '_' || ch == '.' || ch == '$' {
                s.push(ch);
                chars.next();
            } else {
                break;
            }
        }
        if !s.is_empty() {
            tokens.push(s);
        } else {
            // unknown char, skip
            chars.next();
        }
    }
    tokens
}

/// Parse CTEs: WITH name AS (...), name2 AS (...) SELECT ...
fn parse_ctes(sql: &str, target_id: &str, source_name: &str) -> (Vec<Node>, Vec<Edge>, Vec<String>) {
    let mut nodes: Vec<Node> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    let upper = sql.to_uppercase();
    if !upper.trim_start().starts_with("WITH") {
        return (nodes, edges, warnings);
    }
    // find position after WITH
    let with_pos = upper.find("WITH").unwrap() + 4;
    let rest = &sql[with_pos..];
    // parse cte definitions: name AS ( ... ) , ...
    let mut i = 0;
    let chars: Vec<char> = rest.chars().collect();
    let len = chars.len();

    let mut known_ctes: HashSet<String> = HashSet::new();

    loop {
        // skip whitespace and commas
        while i < len && (chars[i].is_whitespace() || chars[i] == ',') {
            i += 1;
        }
        if i >= len { break; }
        // read identifier
        let start = i;
        while i < len && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.') {
            i += 1;
        }
        if i == start { break; }
        let name: String = chars[start..i].iter().collect();
        let upper_name = name.to_uppercase();
        if upper_name == "SELECT" {
            // reached final select
            break;
        }
        // skip whitespace
        while i < len && chars[i].is_whitespace() { i += 1; }
        // expect AS
        if i + 2 <= len {
            let next2: String = chars[i..(i+2).min(len)].iter().collect();
            if next2.to_uppercase() != "AS" {
                // not a CTE pattern, bail
                break;
            }
            i += 2;
        } else {
            break;
        }
        // skip whitespace
        while i < len && chars[i].is_whitespace() { i += 1; }
        if i >= len || chars[i] != '(' { break; }
        // extract balanced parens
        let body_start = i;
        let mut depth: i32 = 0;
        let mut in_single = false;
        let mut end = i;
        while end < len {
            let c = chars[end];
            if c == '\'' { in_single = !in_single; }
            if !in_single {
                if c == '(' { depth += 1; }
                if c == ')' {
                    depth -= 1;
                    if depth == 0 { end += 1; break; }
                }
            }
            end += 1;
        }
        let body: String = chars[body_start+1..end.saturating_sub(1)].iter().collect();
        let cte_id = normalize_id(&name);
        known_ctes.insert(cte_id.clone());
        nodes.push(Node {
            id: cte_id.clone(),
            label: name.clone(),
            kind: NodeKind::Cte,
            columns: vec![],
            source: Some(source_name.to_string()),
        });
        // CTE depends on refs in its body (but not on itself or unknown forward refs except real tables)
        let (deps, dep_edges, mut w) = extract_dependencies(&body, &cte_id);
        for dep in deps {
            // dep might be another CTE or a real table
            let kind = if known_ctes.contains(&dep) { NodeKind::Cte } else { NodeKind::Unknown };
            nodes.push(Node {
                id: dep.clone(),
                label: dep.clone(),
                kind,
                columns: vec![],
                source: None,
            });
        }
        edges.extend(dep_edges);
        // Also the final target depends on this CTE? Not directly; the final select will reference it.
        warnings.append(&mut w);
        i = end;
        // continue loop to see comma + next CTE or final SELECT
    }

    // The target depends on CTEs referenced in final select - handled by caller.
    // But also some pipelines treat the final select as depending on the last CTE; we don't assume that.
    let _ = (target_id,);
    (nodes, edges, warnings)
}

fn extract_final_select_after_ctes(sql: &str) -> Option<String> {
    // Find the final SELECT that is not inside parens at top level of WITH
    let upper = sql.to_uppercase();
    if !upper.trim_start().starts_with("WITH") {
        return None;
    }
    // Walk through, tracking paren depth; the first SELECT at depth 0 after we've seen at least one CTE is the final.
    let chars: Vec<char> = sql.chars().collect();
    let mut i = 0;
    // skip "WITH"
    while i < chars.len() && chars[i].is_whitespace() { i += 1; }
    i += 4; // "WITH"
    let mut depth: i32 = 0;
    let mut in_single = false;
    let mut saw_cte = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' { in_single = !in_single; i += 1; continue; }
        if in_single { i += 1; continue; }
        if c == '(' { depth += 1; i += 1; continue; }
        if c == ')' { depth -= 1; if depth < 0 { depth = 0; } i += 1; continue; }
        if depth == 0 {
            // check for AS (marks CTE) or SELECT
            if i + 2 <= chars.len() {
                let two: String = chars[i..i+2].iter().collect();
                if two.to_uppercase() == "AS" {
                    // make sure it's a word boundary
                    let before_ok = i == 0 || !chars[i-1].is_alphanumeric();
                    let after_ok = i + 2 >= chars.len() || !chars[i+2].is_alphanumeric();
                    if before_ok && after_ok { saw_cte = true; }
                }
            }
            if saw_cte && i + 6 <= chars.len() {
                let word: String = chars[i..i+6].iter().collect();
                if word.to_uppercase() == "SELECT" {
                    let before_ok = i == 0 || !chars[i-1].is_alphanumeric();
                    let after_ok = i + 6 >= chars.len() || !chars[i+6].is_alphanumeric();
                    if before_ok && after_ok {
                        return Some(chars[i..].iter().collect());
                    }
                }
            }
        }
        i += 1;
    }
    None
}

/// Parse CSV content and produce a profile.
pub fn parse_csv(content: &str, file_name: &str) -> CsvProfile {
    let mut warnings: Vec<String> = Vec::new();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_field = String::new();
    let mut in_quotes = false;
    let mut chars = content.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if let Some(&'"') = chars.peek() {
                    // escaped quote
                    current_field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                current_field.push(c);
            }
        } else {
            match c {
                '"' => in_quotes = true,
                ',' => {
                    current_row.push(current_field.clone());
                    current_field.clear();
                }
                '\n' => {
                    current_row.push(current_field.clone());
                    current_field.clear();
                    // skip empty trailing row
                    if !(current_row.len() == 1 && current_row[0].trim().is_empty()) {
                        rows.push(current_row.clone());
                    }
                    current_row.clear();
                }
                '\r' => {
                    // handle CRLF
                }
                _ => current_field.push(c),
            }
        }
    }
    // flush last field/row
    if in_quotes {
        warnings.push("CSV ended while inside a quoted field; result may be truncated".to_string());
    }
    if !current_field.is_empty() || !current_row.is_empty() {
        current_row.push(current_field);
        if !(current_row.len() == 1 && current_row[0].trim().is_empty()) {
            rows.push(current_row);
        }
    }

    if rows.is_empty() {
        return CsvProfile {
            file_name: file_name.to_string(),
            row_count: 0,
            columns: vec![],
            parse_warnings: warnings,
        };
    }

    let headers: Vec<String> = rows[0].iter().map(|h| h.trim().to_string()).collect();
    let data_rows = &rows[1..];
    let row_count = data_rows.len();

    let mut columns: Vec<ColumnProfile> = Vec::new();
    for (col_idx, header) in headers.iter().enumerate() {
        let mut null_count: usize = 0;
        let mut values: Vec<String> = Vec::new();
        let mut unique: HashSet<String> = HashSet::new();
        let mut hll = HyperLogLog::new(12); // 4096 registers, ~1.625% standard error
        let mut bloom = BloomFilter::with_capacity(row_count.max(16), 0.01);

        for row in data_rows {
            let raw = row.get(col_idx).map(|s| s.as_str()).unwrap_or("");
            let val = raw.trim().to_string();
            if val.is_empty() || val.eq_ignore_ascii_case("null") || val.eq_ignore_ascii_case("na") || val.eq_ignore_ascii_case("n/a") {
                null_count += 1;
                continue;
            }
            hll.add(&val);
            bloom.insert(&val);
            unique.insert(val.clone());
            if values.len() < 5 {
                values.push(val);
            }
        }

        let inferred_type = infer_type(&unique);
        let distinct_exact = unique.len();
        let distinct_estimate = if row_count > 0 { hll.count() } else { 0.0 };
        let null_rate = if row_count > 0 { null_count as f64 / row_count as f64 } else { 0.0 };

        columns.push(ColumnProfile {
            name: if header.is_empty() { format!("col_{}", col_idx + 1) } else { header.clone() },
            inferred_type,
            null_count,
            null_rate,
            distinct_estimate,
            distinct_exact,
            sample_values: values,
            hll: HllReport {
                p: hll.p,
                m_registers: hll.m,
                estimate: distinct_estimate,
                standard_error: hll.standard_error(),
                standard_error_pct: hll.standard_error() * 100.0,
                memory_bytes: hll.memory_bytes(),
            },
            bloom: BloomReport {
                m_bits: bloom.m,
                k_hashes: bloom.k,
                inserted: bloom.n,
                memory_bytes: bloom.memory_bytes(),
                fill_ratio: bloom.fill_ratio(),
                estimated_fp_rate: bloom.false_positive_probability(),
            },
        });
    }

    CsvProfile {
        file_name: file_name.to_string(),
        row_count,
        columns,
        parse_warnings: warnings,
    }
}

fn infer_type(values: &HashSet<String>) -> String {
    if values.is_empty() {
        return "EMPTY".to_string();
    }
    let mut all_int = true;
    let mut all_float = true;
    let mut all_bool = true;
    let mut all_ts = true;

    for v in values.iter().take(500) {
        let vl = v.to_lowercase();
        if !(vl == "true" || vl == "false" || vl == "0" || vl == "1" || vl == "yes" || vl == "no") {
            all_bool = false;
        }
        if v.parse::<i64>().is_err() {
            all_int = false;
        }
        if v.parse::<f64>().is_err() {
            all_float = false;
        }
        if !looks_like_timestamp(v) {
            all_ts = false;
        }
    }

    if all_bool && !all_int {
        // "true"/"false" strings
        return "BOOLEAN".to_string();
    }
    if all_int {
        return "INT".to_string();
    }
    if all_float {
        return "FLOAT".to_string();
    }
    if all_ts {
        return "TIMESTAMP".to_string();
    }
    "STRING".to_string()
}

fn looks_like_timestamp(s: &str) -> bool {
    // Very simple heuristic: YYYY-MM-DD or contains 'T' with dashes/colons
    let bytes = s.as_bytes();
    if bytes.len() >= 10 {
        let is_date = bytes.len() >= 10
            && bytes[0].is_ascii_digit()
            && bytes[1].is_ascii_digit()
            && bytes[2].is_ascii_digit()
            && bytes[3].is_ascii_digit()
            && bytes[4] == b'-'
            && bytes[7] == b'-';
        if is_date { return true; }
    }
    false
}

/// Compute join suggestions from explicit named value sets.
pub fn compute_join_suggestions_from_sets(
    named_sets: &[(String, String, HashSet<String>)], // (table, column, values)
    threshold: f64,
) -> Vec<JoinSuggestion> {
    let mut suggestions: Vec<JoinSuggestion> = Vec::new();
    for i in 0..named_sets.len() {
        for j in (i + 1)..named_sets.len() {
            let (lt, lc, la) = &named_sets[i];
            let (rt, rc, ra) = &named_sets[j];
            if lt == rt {
                continue; // skip same-table
            }
            // Skip empty sets
            if la.is_empty() || ra.is_empty() {
                continue;
            }
            let jaccard = jaccard_similarity(la, ra);
            if jaccard >= threshold {
                let intersection_size = la.intersection(ra).count();
                let union_size = la.union(ra).count();
                suggestions.push(JoinSuggestion {
                    left_table: lt.clone(),
                    left_column: lc.clone(),
                    right_table: rt.clone(),
                    right_column: rc.clone(),
                    jaccard,
                    left_distinct: la.len(),
                    right_distinct: ra.len(),
                    intersection_size,
                    union_size,
                });
            }
        }
    }
    suggestions.sort_by(|a, b| b.jaccard.partial_cmp(&a.jaccard).unwrap_or(std::cmp::Ordering::Equal));
    suggestions
}

/// Build a graph node for a CSV profile.
pub fn csv_profile_to_node(profile: &CsvProfile) -> Node {
    let id = normalize_id(&source_name_to_model(&profile.file_name));
    Node {
        id: id.clone(),
        label: id,
        kind: NodeKind::Csv,
        columns: profile.columns.iter().map(|c| c.name.clone()).collect(),
        source: Some(profile.file_name.clone()),
    }
}

/// Parse CSV and also return the raw unique value sets per column (for Jaccard).
pub fn parse_csv_with_sets(content: &str, file_name: &str) -> (CsvProfile, Vec<(String, String, HashSet<String>)>) {
    // We'll reparse to collect sets. Simpler to do it once here.
    let mut warnings: Vec<String> = Vec::new();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_field = String::new();
    let mut in_quotes = false;
    let mut chars = content.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if let Some(&'"') = chars.peek() {
                    current_field.push('"');
                    chars.next();
                } else {
                    in_quotes = false;
                }
            } else {
                current_field.push(c);
            }
        } else {
            match c {
                '"' => in_quotes = true,
                ',' => {
                    current_row.push(current_field.clone());
                    current_field.clear();
                }
                '\n' => {
                    current_row.push(current_field.clone());
                    current_field.clear();
                    if !(current_row.len() == 1 && current_row[0].trim().is_empty()) {
                        rows.push(current_row.clone());
                    }
                    current_row.clear();
                }
                '\r' => {}
                _ => current_field.push(c),
            }
        }
    }
    if !current_field.is_empty() || !current_row.is_empty() {
        current_row.push(current_field);
        if !(current_row.len() == 1 && current_row[0].trim().is_empty()) {
            rows.push(current_row);
        }
    }

    if rows.is_empty() {
        let profile = CsvProfile { file_name: file_name.to_string(), row_count: 0, columns: vec![], parse_warnings: warnings };
        return (profile, vec![]);
    }

    let headers: Vec<String> = rows[0].iter().map(|h| h.trim().to_string()).collect();
    let data_rows = &rows[1..];
    let row_count = data_rows.len();
    let table_id = normalize_id(&source_name_to_model(file_name));

    let mut columns: Vec<ColumnProfile> = Vec::new();
    let mut sets: Vec<(String, String, HashSet<String>)> = Vec::new();

    for (col_idx, header) in headers.iter().enumerate() {
        let mut null_count: usize = 0;
        let mut sample_values: Vec<String> = Vec::new();
        let mut unique: HashSet<String> = HashSet::new();
        let mut hll = HyperLogLog::new(12);
        let mut bloom = BloomFilter::with_capacity(row_count.max(16), 0.01);

        for row in data_rows {
            let raw = row.get(col_idx).map(|s| s.as_str()).unwrap_or("");
            let val = raw.trim().to_string();
            if val.is_empty() || val.eq_ignore_ascii_case("null") || val.eq_ignore_ascii_case("na") || val.eq_ignore_ascii_case("n/a") {
                null_count += 1;
                continue;
            }
            hll.add(&val);
            bloom.insert(&val);
            unique.insert(val.clone());
            if sample_values.len() < 5 {
                sample_values.push(val);
            }
        }

        let inferred_type = infer_type(&unique);
        let distinct_exact = unique.len();
        let distinct_estimate = if row_count > 0 { hll.count() } else { 0.0 };
        let null_rate = if row_count > 0 { null_count as f64 / row_count as f64 } else { 0.0 };
        let col_name = if header.is_empty() { format!("col_{}", col_idx + 1) } else { header.clone() };

        columns.push(ColumnProfile {
            name: col_name.clone(),
            inferred_type,
            null_count,
            null_rate,
            distinct_estimate,
            distinct_exact,
            sample_values,
            hll: HllReport {
                p: hll.p,
                m_registers: hll.m,
                estimate: distinct_estimate,
                standard_error: hll.standard_error(),
                standard_error_pct: hll.standard_error() * 100.0,
                memory_bytes: hll.memory_bytes(),
            },
            bloom: BloomReport {
                m_bits: bloom.m,
                k_hashes: bloom.k,
                inserted: bloom.n,
                memory_bytes: bloom.memory_bytes(),
                fill_ratio: bloom.fill_ratio(),
                estimated_fp_rate: bloom.false_positive_probability(),
            },
        });

        sets.push((table_id.clone(), col_name, unique));
    }

    let profile = CsvProfile {
        file_name: file_name.to_string(),
        row_count,
        columns,
        parse_warnings: warnings,
    };
    (profile, sets)
}
