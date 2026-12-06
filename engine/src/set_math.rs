use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Jaccard similarity: |A ∩ B| / |A ∪ B|
pub fn jaccard_similarity(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let intersection = a.intersection(b).count() as f64;
    let union = a.union(b).count() as f64;
    if union == 0.0 {
        0.0
    } else {
        intersection / union
    }
}

/// A simple Bloom filter with k hash functions.
/// Uses double hashing: h_i(x) = (h1(x) + i * h2(x)) mod m
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BloomFilter {
    pub bit_array: Vec<bool>,
    pub m: usize, // number of bits
    pub k: usize, // number of hash functions
    pub n: usize, // number of inserted elements
}

impl BloomFilter {
    /// Create a Bloom filter sized for expected_items with target false positive rate.
    /// m = - (n * ln(p)) / (ln(2)^2)
    /// k = (m/n) * ln(2)
    pub fn with_capacity(expected_items: usize, target_fp_rate: f64) -> Self {
        let n = expected_items.max(1);
        let p = target_fp_rate.clamp(1e-9, 0.999_999_999);
        let ln2 = std::f64::consts::LN_2;
        let m = (-(n as f64) * p.ln() / (ln2 * ln2)).ceil() as usize;
        let m = m.max(8);
        let k = ((m as f64 / n as f64) * ln2).round() as usize;
        let k = k.max(1);
        Self {
            bit_array: vec![false; m],
            m,
            k,
            n: 0,
        }
    }

    /// Create with explicit m and k (useful for tests).
    pub fn new(m: usize, k: usize) -> Self {
        Self {
            bit_array: vec![false; m.max(1)],
            m: m.max(1),
            k: k.max(1),
            n: 0,
        }
    }

    fn hash1(s: &str) -> u64 {
        // FNV-1a 64-bit
        let mut hash: u64 = 0xcbf29ce484222325;
        for b in s.as_bytes() {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        hash
    }

    fn hash2(s: &str) -> u64 {
        // DJB2-ish 64-bit variant with different seed
        let mut hash: u64 = 0x1234_5678_9abc_def0;
        for b in s.as_bytes() {
            hash = hash.wrapping_mul(31).wrapping_add(*b as u64);
            hash ^= hash >> 33;
        }
        // ensure odd to help with double hashing coverage
        hash | 1
    }

    fn indices(&self, item: &str) -> Vec<usize> {
        let h1 = Self::hash1(item);
        let h2 = Self::hash2(item);
        (0..self.k)
            .map(|i| {
                let combined = h1.wrapping_add((i as u64).wrapping_mul(h2));
                (combined % (self.m as u64)) as usize
            })
            .collect()
    }

    pub fn insert(&mut self, item: &str) {
        let idxs = self.indices(item);
        for idx in idxs {
            self.bit_array[idx] = true;
        }
        self.n += 1;
    }

    pub fn might_contain(&self, item: &str) -> bool {
        self.indices(item).iter().all(|&idx| self.bit_array[idx])
    }

    /// Theoretical false positive probability: (1 - e^(-k*n/m))^k
    pub fn false_positive_probability(&self) -> f64 {
        let k = self.k as f64;
        let n = self.n as f64;
        let m = self.m as f64;
        (1.0 - (-k * n / m).exp()).powf(k)
    }

    pub fn memory_bytes(&self) -> usize {
        // bit array stored as Vec<bool> in Rust is 1 byte per bool; report logical bits too.
        // We'll report the actual byte size of the bit storage for honesty.
        self.bit_array.len()
    }

    pub fn fill_ratio(&self) -> f64 {
        let set = self.bit_array.iter().filter(|&&b| b).count();
        set as f64 / self.m as f64
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BloomReport {
    pub m_bits: usize,
    pub k_hashes: usize,
    pub inserted: usize,
    pub memory_bytes: usize,
    pub fill_ratio: f64,
    pub estimated_fp_rate: f64,
}

/// HyperLogLog cardinality estimator.
/// Uses p bits for register index (m = 2^p registers), standard error ~ 1.04/sqrt(m).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HyperLogLog {
    pub p: u8,
    pub m: usize,
    pub registers: Vec<u8>,
}

impl HyperLogLog {
    pub fn new(p: u8) -> Self {
        let p = p.clamp(4, 18);
        let m = 1usize << p;
        Self {
            p,
            m,
            registers: vec![0; m],
        }
    }

    fn hash64(s: &str) -> u64 {
        // FNV-1a 64-bit
        let mut hash: u64 = 0xcbf29ce484222325;
        for b in s.as_bytes() {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
        // Mix (MurmurHash3 fmix64 style) for better distribution
        hash ^= hash >> 33;
        hash = hash.wrapping_mul(0xff51afd7ed558ccd);
        hash ^= hash >> 33;
        hash = hash.wrapping_mul(0xc4ceb9fe1a85ec53);
        hash ^= hash >> 33;
        hash
    }

    fn alpha(m: usize) -> f64 {
        match m {
            16 => 0.673,
            32 => 0.697,
            64 => 0.709,
            _ => 0.7213 / (1.0 + 1.079 / (m as f64)),
        }
    }



    pub fn add(&mut self, value: &str) {
        let x = Self::hash64(value);
        let p = self.p as u32;
        let idx = (x >> (64 - p)) as usize; // top p bits
        // Take lower (64-p) bits for rank computation
        let w_bits = 64 - self.p;
        let w = x & ((1u64 << w_bits) - 1);
        // rho counts leading zeros in the w_bits-wide value, plus 1
        let rank = if w == 0 {
            w_bits + 1
        } else {
            (w.leading_zeros() as u8).saturating_sub(self.p) + 1
        };
        let idx = idx.min(self.m - 1);
        if rank > self.registers[idx] {
            self.registers[idx] = rank;
        }
    }

    pub fn count(&self) -> f64 {
        let m = self.m as f64;
        let alpha = Self::alpha(self.m);
        let sum: f64 = self
            .registers
            .iter()
            .map(|&r| 2f64.powi(-(r as i32)))
            .sum();
        let raw = alpha * m * m / sum;

        // Small range correction (linear counting)
        let v = self.registers.iter().filter(|&&r| r == 0).count() as f64;
        let estimate = if raw <= 2.5 * m && v > 0.0 {
            m * (m / v).ln()
        } else {
            raw
        };

        // Large range correction not needed for 64-bit hashes in our use case
        estimate
    }

    pub fn standard_error(&self) -> f64 {
        1.04 / (self.m as f64).sqrt()
    }

    pub fn memory_bytes(&self) -> usize {
        self.registers.len()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HllReport {
    pub p: u8,
    pub m_registers: usize,
    pub estimate: f64,
    pub standard_error: f64,
    pub standard_error_pct: f64,
    pub memory_bytes: usize,
}
