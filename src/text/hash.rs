//! Stable, dependency-free hashing for cache fingerprints and stamps.
//!
//! This is not a cryptographic hash; it only needs to be deterministic across
//! processes, platforms and Rust versions so stored fingerprints stay valid.

/// FNV-1a 128-bit state.
pub struct StableHasher {
    state: u128,
}

impl StableHasher {
    const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

    pub fn new() -> Self {
        Self {
            state: Self::OFFSET,
        }
    }

    pub fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.state ^= u128::from(*byte);
            self.state = self.state.wrapping_mul(Self::PRIME);
        }
    }

    /// Hashes a length-prefixed string so concatenation cannot collide.
    pub fn write_str(&mut self, value: &str) {
        self.write(&(value.len() as u64).to_le_bytes());
        self.write(value.as_bytes());
    }

    pub fn finish_hex(&self) -> String {
        format!("{:032x}", self.state)
    }
}

impl Default for StableHasher {
    fn default() -> Self {
        Self::new()
    }
}

/// Hex digest of a byte slice.
pub fn stable_hash_hex(bytes: &[u8]) -> String {
    let mut hasher = StableHasher::new();
    hasher.write(bytes);
    hasher.finish_hex()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_input_has_same_digest_and_length_prefix_separates_fields() {
        assert_eq!(stable_hash_hex(b"abc"), stable_hash_hex(b"abc"));
        assert_ne!(stable_hash_hex(b"abc"), stable_hash_hex(b"abd"));
        let mut first = StableHasher::new();
        first.write_str("ab");
        first.write_str("c");
        let mut second = StableHasher::new();
        second.write_str("a");
        second.write_str("bc");
        assert_ne!(first.finish_hex(), second.finish_hex());
    }
}