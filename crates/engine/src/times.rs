//! Where the time of a picture goes, for the menu **Diagnostics**.
use crate::draw::{Event, Kind};

/// How much one picture counts in the average frame rate, and the seconds
/// between updates that anyone sees. Both keep the number readable.
const FRAME_WEIGHT: f64 = 0.07;
const RATE_UPDATE: f64 = 0.125;

/// What a row is about, in the order of `Row`.
const ROWS: [&str; 3] = ["Between frames", "Processor", "Graphics chip"];

#[derive(Clone, Copy)]
enum Row {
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
struct Times {
    sums: [Sum; 3],
}
impl Times {
    /// The first table, until a second has passed.
    fn empty() -> Vec<[String; 3]> {
        table(&[Sum::default(); 3])
    }
    /// The result is the table for the last second, when that is over.
    fn add(&mut self, row: Row, milliseconds: f64) -> Option<Vec<[String; 3]>> {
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
/// What the menu can put above everything else on screen.
#[derive(Default)]
pub struct Meter {
    pub shows_rate: bool,
    /// Pictures in a second.
    pub rate: f64,
    /// Rows of the table of times. Empty while it is off.
    pub table: Vec<[String; 3]>,
    times: Option<Times>,
    /// Average seconds per picture, and seconds since `rate` changed.
    frame_time: f64,
    untold: f64,
}
impl Meter {
    /// Seconds have passed since the last picture. True if `rate` is new.
    pub fn count(&mut self, seconds: f64) -> bool {
        self.time(Row::Picture, seconds * 1000.);
        if seconds <= 0. {
            return false;
        }
        if self.frame_time == 0. {
            self.frame_time = seconds;
        }
        self.frame_time += (seconds - self.frame_time) * FRAME_WEIGHT;
        self.untold += seconds;
        let is_new = self.untold >= RATE_UPDATE;
        if is_new {
            self.untold = 0.;
            self.rate = 1. / self.frame_time;
        }
        is_new
    }
    /// The menu switches something, or a time was measured.
    pub fn event(&mut self, event: &Event) {
        match (event.kind, event.code) {
            (Kind::Show, 0) => self.shows_rate = event.down != 0,
            (Kind::Show, _) => {
                self.times = (event.down != 0).then(Times::default);
                let table = self.times.as_ref().map(|_| Times::empty());
                self.table = table.unwrap_or_default();
            }
            (Kind::Time, 0) => self.time(Row::Processor, event.x.into()),
            (Kind::Time, _) => self.time(Row::Graphics, event.x.into()),
            _ => {}
        }
    }
    fn time(&mut self, row: Row, milliseconds: f64) {
        let times = self.times.as_mut();
        if let Some(table) = times.and_then(|times| times.add(row, milliseconds)) {
            self.table = table;
        }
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
        assert_eq!(table[1], ["Between frames", "10.1", "20.0"]);
        assert_eq!(table[2], ["Processor", "2.1", "12.0"]);
        assert_eq!(table[3], ["Graphics chip", "-", "-"]);
        let next = times.add(Row::Picture, 1000.).unwrap();
        assert_eq!(next[1], ["Between frames", "1000.0", "1000.0"]);
        assert_eq!(next[2][1], "-");
    }
}
