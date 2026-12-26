//! Sums over the files of shapes. A server on the Internet asks each player
//! for one, to find out whether both have the same files.
use super::Sim;
use crate::{archive, engine::vm::Vm};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sum {
    pub crc: u32,
    pub size: u32,
}

impl Vm<Sim> {
    /// The sum of one file. None if it isn't there.
    pub(super) fn file_sum(&mut self, path: &str) -> Option<Sum> {
        if let Some(known) = self.host.space.sums.get(path) {
            return *known;
        }
        let sum = self.files.read(path).ok().map(|bytes| Sum {
            crc: archive::sum(&bytes),
            size: bytes.len() as u32,
        });
        self.host.space.sums.insert(path.into(), sum);
        sum
    }
    /// The sum of all shapes, as in the original (`0x440580`). The datablocks
    /// have to be in the order of their numbers.
    pub(super) fn shapes_sum(&mut self, seed: u32, textures: bool, datablocks: &[u32]) -> Sum {
        let mut total = Sum { crc: 0, size: 0 };
        let mut crc = seed;
        for &id in datablocks {
            if !self.host.is_a(id, "ShapeBaseData") {
                continue;
            }
            let file = self.host.text(id, "shapeFile");
            let Some(model) = self.model(&file) else {
                continue;
            };
            let mut add = |sum: Option<Sum>| {
                let Some(Sum { crc: next, size }) = sum else {
                    return false;
                };
                crc = archive::join_sums(crc, next, size);
                total = Sum {
                    crc,
                    size: total.size.wrapping_add(size),
                };
                true
            };
            add(self.file_sum(&format!("shapes/{file}")));
            // Players can wear skins of their own.
            if !textures || self.host.is_a(id, "PlayerData") {
                continue;
            }
            for material in &model.materials {
                let path = format!("textures/{}", material.name);
                if add(self.file_sum(&format!("{path}.png"))) {
                    add(self.file_sum(&format!("{path}.bm8")));
                }
            }
        }
        total.crc = total.crc.wrapping_add(total.size);
        total
    }
}
