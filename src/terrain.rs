//! The layers and holes of a terrain file.
use crate::invalid;
use std::io::{self, Cursor, Read};

/// Up to eight pictures and how much of each every corner shows.
pub(crate) struct Materials {
    pub names: Vec<String>,
    pub weights: Vec<[u8; 8]>,
}

impl Materials {
    pub(crate) fn parse(data: &[u8]) -> io::Result<Self> {
        let mut reader = Cursor::new(data);
        reader.set_position(196609);
        let mut names = Vec::new();
        for _ in 0..8 {
            let mut len = [0];
            reader.read_exact(&mut len)?;
            let mut name = vec![0; len[0] as usize];
            reader.read_exact(&mut name)?;
            if !name.is_empty() {
                let name = String::from_utf8(name).map_err(|_| invalid("invalid material name"))?;
                names.push(name.strip_prefix("terrain.").unwrap_or(&name).to_owned());
            }
        }
        if !(1..=8).contains(&names.len()) {
            return Err(invalid("expected one to eight terrain layers"));
        }
        let mut weights = vec![[0; 8]; 65536];
        let mut plane = vec![0; 65536];
        for layer in 0..names.len() {
            reader.read_exact(&mut plane)?;
            for (pixel, &weight) in weights.iter_mut().zip(&plane) {
                pixel[layer] = weight;
            }
        }
        Ok(Self { names, weights })
    }
}

/// Squares without ground, as 1. Each number packs a start and a length.
pub(crate) fn empty_squares(runs: &str) -> io::Result<Vec<u8>> {
    let mut mask = vec![0; 65536];
    for run in runs.split_whitespace() {
        let packed = run
            .parse::<u32>()
            .map_err(|_| invalid("bad emptySquares run"))?;
        let start = (packed & 65535) as usize;
        let len = (packed >> 16) as usize;
        mask.get_mut(start..start + len)
            .ok_or_else(|| invalid("emptySquares exceeds map"))?
            .fill(1);
    }
    Ok(mask)
}
