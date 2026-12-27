//! Where the time of a picture goes, for the menu **Diagnostics**.

/// What a row is about, in the order of `Row`.
const ROWS: [&str; 3] = ["Between pictures", "Processor", "Graphics chip"];

#[derive(Clone, Copy)]
pub enum Row {
    Picture,
    Processor,
    Graphics,
}
#[derive(Clone, Copy, Default)]
struct Sum {
    total: f64,
    count: u32,
    worst: f64,
}
/// Adds up one second at a time, so that a slow picture can be read.
#[derive(Default)]
pub struct Times {
    sums: [Sum; 3],
}
impl Times {
    /// The first table, until a second has passed.
    pub fn empty() -> Vec<[String; 3]> {
        table(&[Sum::default(); 3])
    }
    /// The result is the table for the last second, when that is over.
    pub fn add(&mut self, row: Row, milliseconds: f64) -> Option<Vec<[String; 3]>> {
        let sum = &mut self.sums[row as usize];
        sum.total += milliseconds;
        sum.count += 1;
        sum.worst = sum.worst.max(milliseconds);
        if self.sums[Row::Picture as usize].total < 1000. {
            return None;
        }
        Some(table(&std::mem::take(&mut self.sums)))
    }
}
fn table(sums: &[Sum; 3]) -> Vec<[String; 3]> {
    let head = ["Milliseconds", "average", "slowest"].map(String::from);
    let rows = ROWS.iter().zip(sums).map(|(name, sum)| {
        let numbers = [sum.total / f64::from(sum.count), sum.worst];
        let [average, worst] = numbers.map(|n| match sum.count {
            0 => "-".into(),
            _ => format!("{n:.1}"),
        });
        [(*name).into(), average, worst]
    });
    std::iter::once(head).chain(rows).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_second_has_its_own_table() {
        let mut times = Times::default();
        for _ in 0..98 {
            assert!(times.add(Row::Picture, 10.).is_none());
            assert!(times.add(Row::Processor, 2.).is_none());
        }
        assert!(times.add(Row::Processor, 12.).is_none());
        let table = times.add(Row::Picture, 20.).unwrap();
        assert_eq!(table[1], ["Between pictures", "10.1", "20.0"]);
        assert_eq!(table[2], ["Processor", "2.1", "12.0"]);
        assert_eq!(table[3], ["Graphics chip", "-", "-"]);
        let next = times.add(Row::Picture, 1000.).unwrap();
        assert_eq!(next[1], ["Between pictures", "1000.0", "1000.0"]);
        assert_eq!(next[2][1], "-");
    }
}
