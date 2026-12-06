#[cfg(test)]
mod tests {
    use super::super::set_math::*;
    use std::collections::HashSet;

    fn set(items: &[&str]) -> HashSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn test_jaccard_basic() {
        let a = set(&["1","2","3"]);
        let b = set(&["2","3","4"]);
        let j = jaccard_similarity(&a, &b);
        // intersection {2,3} size 2, union {1,2,3,4} size 4 => 0.5
        assert!((j - 0.5).abs() < 1e-9);
    }

    #[test]
    fn test_jaccard_disjoint() {
        let a = set(&["a","b"]);
        let b = set(&["c","d"]);
        assert_eq!(jaccard_similarity(&a, &b), 0.0);
    }

    #[test]
    fn test_jaccard_identical() {
        let a = set(&["x","y"]);
        let b = set(&["x","y"]);
        assert!((jaccard_similarity(&a, &b) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn test_jaccard_empty() {
        let a: HashSet<String> = HashSet::new();
        let b: HashSet<String> = HashSet::new();
        assert_eq!(jaccard_similarity(&a, &b), 1.0);
    }

    #[test]
    fn test_bloom_basic() {
        let mut bf = BloomFilter::with_capacity(1000, 0.01);
        for i in 0..500 {
            bf.insert(&format!("user_{}", i));
        }
        // no false negatives
        for i in 0..500 {
            assert!(bf.might_contain(&format!("user_{}", i)), "false negative for {}", i);
        }
        // measure false positives on unseen items
        let mut fps = 0;
        let total = 2000;
        for i in 10000..(10000 + total) {
            if bf.might_contain(&format!("user_{}", i)) {
                fps += 1;
            }
        }
        let fp_rate = fps as f64 / total as f64;
        // should be reasonably low (< 5% with target 1%)
        assert!(fp_rate < 0.05, "fp_rate too high: {}", fp_rate);
        assert!(bf.false_positive_probability() > 0.0);
        assert!(bf.false_positive_probability() < 0.1);
    }

    #[test]
    fn test_bloom_empty() {
        let bf = BloomFilter::with_capacity(100, 0.01);
        assert!(!bf.might_contain("anything"));
        assert_eq!(bf.n, 0);
    }

    #[test]
    fn test_hll_basic() {
        let mut hll = HyperLogLog::new(12);
        let n = 10_000usize;
        for i in 0..n {
            hll.add(&format!("item-{}", i));
        }
        let est = hll.count();
        let err = ((est - n as f64) / n as f64).abs();
        // HLL with p=12 has standard error ~1.625%, allow 10% for safety
        assert!(err < 0.10, "HLL estimate {} too far from {}, err={}", est, n, err);
        assert!(hll.standard_error() < 0.05);
    }

    #[test]
    fn test_hll_small() {
        let mut hll = HyperLogLog::new(10);
        for i in 0..50 {
            hll.add(&format!("v{}", i));
        }
        let est = hll.count();
        // small range uses linear counting; should be close
        assert!(est > 20.0 && est < 100.0, "estimate {} out of range", est);
    }

    #[test]
    fn test_hll_duplicates() {
        let mut hll = HyperLogLog::new(12);
        for _ in 0..1000 {
            hll.add("same");
        }
        let est = hll.count();
        assert!(est < 5.0, "duplicate-heavy set should estimate near 1, got {}", est);
    }
}
