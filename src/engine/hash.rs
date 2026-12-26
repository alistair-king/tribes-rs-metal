//! A quick hash for tables that are asked thousands of times for each picture.
//!
//! Whoever chooses the keys could make them collide on purpose. So this is only
//! for keys from our own scripts and tables, or numbers that we give out, and
//! never for what a server or another player sends.
use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
};

pub type Table<K, V> = HashMap<K, V, BuildHasherDefault<Quick>>;

/// An odd number whose bits look random.
const SPREAD: u64 = 0x9e37_79b9_7f4a_7c15;

#[derive(Clone, Default)]
pub struct Quick(u64);
impl Quick {
    fn mix(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(SPREAD);
    }
}
impl Hasher for Quick {
    fn finish(&self) -> u64 {
        // Tables use the lowest and the highest bits, and a product has its
        // best ones at the top.
        self.0.rotate_left(26)
    }
    fn write(&mut self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<8>();
        for word in words {
            self.mix(u64::from_le_bytes(*word));
        }
        if !rest.is_empty() {
            let mut word = [0; 8];
            word[..rest.len()].copy_from_slice(rest);
            self.mix(u64::from_le_bytes(word));
        }
    }
    fn write_u8(&mut self, n: u8) {
        self.mix(n.into());
    }
    fn write_u32(&mut self, n: u32) {
        self.mix(n.into());
    }
    fn write_usize(&mut self, n: usize) {
        self.mix(n as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::Hash;

    /// The numbers and names that we use must not pile up in a few places.
    #[test]
    fn keys_spread_out() {
        const PLACES: usize = 4096;
        fn fullest<K: Hash>(keys: impl Iterator<Item = K>) -> usize {
            let mut places = vec![0; PLACES];
            for key in keys {
                let mut hash = Quick::default();
                key.hash(&mut hash);
                places[hash.finish() as usize % PLACES] += 1;
            }
            places.into_iter().max().unwrap()
        }
        assert!(fullest(0..4096u32) < 10);
        assert!(fullest((0..64usize).flat_map(|a| (0..64usize).map(move |b| (a * 8, b)))) < 10);
        assert!(fullest((0..4096).map(|n| format!("statename{n}"))) < 10);
        assert!(fullest((0..4096).map(|n| format!("{n}bot"))) < 10);
    }
}
