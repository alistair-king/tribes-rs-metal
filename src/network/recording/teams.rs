//! Initial target manager table. The two optional words before each target's
//! strings include the viewer-relative friendly mask. Keep holes and scenery
//! in the numbering, including the 32 reserved sensor group slots.
use super::{radio::Codebook, Protocol, Reader};

pub(super) fn read(bytes: &[u8], protocol: Protocol, book: Option<&Codebook>) -> Vec<Option<bool>> {
    // Both layouts have a cleared span before the first player. Require a
    // complete table and consistent groups before accepting an alignment.
    for (i, &byte) in bytes.iter().enumerate().skip(12) {
        if byte == 0 || bytes[i - 12..i] != [0; 12] {
            continue;
        }
        let mut r = Reader {
            bytes,
            pos: i * 8 + byte.trailing_zeros() as usize,
        };
        if let Some(table) = table(&mut r, protocol, book) {
            return table;
        }
    }
    Vec::new()
}

fn table(
    r: &mut Reader<'_>,
    protocol: Protocol,
    book: Option<&Codebook>,
) -> Option<Vec<Option<bool>>> {
    let mut slots = vec![None; 512];
    let mut groups = [None; 32];
    let mut count = 0;
    for slot in &mut slots[32..] {
        if r.get(1)? == 0 {
            continue;
        }
        let mut masks = [0; 2];
        for mask in &mut masks {
            if r.get(1)? != 0 {
                *mask = r.get(32)?;
            }
        }
        let mut fields = 0;
        for _ in 0..5 {
            if r.get(1)? == 0 {
                continue;
            }
            fields += 1;
            if protocol == Protocol::Timestamped {
                r.get(16)?;
            } else {
                book?.string(r)?;
            }
        }
        let group = r.get(5)? as usize;
        let render = r.get(9)?;
        if r.get(1)? != 0 {
            r.get(11)?;
        }
        r.get(7)?;
        if fields == 5 && group != 0 && render == 1 && masks[0] == 1 && masks[1] <= 1 {
            let friendly = masks[1] != 0;
            if groups[group]
                .replace(friendly)
                .is_some_and(|prev| prev != friendly)
            {
                return None;
            }
            *slot = Some(friendly);
            count += 1;
        }
    }
    slots[..32].copy_from_slice(&groups);
    (count >= 2).then_some(slots)
}

// The first 32 slots are indexed by sensor group. Only infer the viewer's
// team when the two CTF groups agree on a unique friendly side.
pub(super) fn viewer_team(slots: &[Option<bool>]) -> Option<crate::movement::CtfTeam> {
    use crate::movement::CtfTeam;
    match slots.get(1..3)? {
        [Some(true), Some(false)] => Some(CtfTeam::One),
        [Some(false), Some(true)] => Some(CtfTeam::Two),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::Writer;

    #[test]
    fn keeps_empty_slots_and_rejects_inconsistent_groups() {
        let book = Codebook::build(&[0; 256]).unwrap();
        for protocol in [Protocol::Timestamped, Protocol::Compact] {
            for conflict in [false, true] {
                let mut bytes = [0; 160];
                let mut w = Writer {
                    bytes: &mut bytes,
                    pos: 107,
                };
                for team in [1, 2] {
                    w.put(1, 1);
                    w.put(1, 1);
                    w.put(1, 32);
                    w.put(u32::from(team == 1), 1);
                    if team == 1 {
                        w.put(1, 32);
                    }
                    for _ in 0..5 {
                        w.put(1, 1);
                        if protocol == Protocol::Timestamped {
                            w.put(622, 16);
                        } else {
                            w.put(0, 1);
                            w.put(1, 8);
                            w.put(65, 8);
                        }
                    }
                    w.put(if conflict { 1 } else { team }, 5);
                    w.put(1, 9);
                    w.put(1, 1);
                    w.put(187, 11);
                    w.put(42, 7);
                    w.put(0, 1);
                }
                let mut slots = read(&bytes, protocol, Some(&book));
                if conflict {
                    assert!(slots.is_empty());
                } else {
                    assert_eq!(&slots[1..3], &[Some(true), Some(false)]);
                    assert_eq!(&slots[32..35], &[Some(true), None, Some(false)]);
                    assert_eq!(viewer_team(&slots), Some(crate::movement::CtfTeam::One));
                    slots.swap(1, 2);
                    assert_eq!(viewer_team(&slots), Some(crate::movement::CtfTeam::Two));
                    slots[1] = None;
                    assert_eq!(viewer_team(&slots), None);
                }
                assert!(read(&bytes[..60], protocol, Some(&book)).is_empty());
            }
        }
    }
}
