//! The visual rows of one wrapped logical line.
//!
//! A wrap boundary is one offset with two places on screen: the end of a row
//! and the start of the next. [`Affinity`] says which one the caret means.

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Affinity {
    /// The end of the earlier row.
    Upstream,
    /// The start of the later row.
    #[default]
    Downstream,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Rows {
    /// Byte offset at which each row starts; the first is 0.
    starts: Vec<usize>,
    len: usize,
}

impl Rows {
    pub fn new(wraps: impl IntoIterator<Item = usize>, len: usize) -> Self {
        let mut starts = vec![0];
        starts.extend(wraps);
        Self { starts, len }
    }

    pub fn count(&self) -> usize {
        self.starts.len()
    }

    pub fn start(&self, row: usize) -> usize {
        self.starts[row]
    }

    pub fn end(&self, row: usize) -> usize {
        self.starts.get(row + 1).copied().unwrap_or(self.len)
    }

    pub fn row_of(&self, offset: usize, affinity: Affinity) -> usize {
        let after = self.starts.partition_point(|&s| s < offset);
        let on_boundary = self.starts.get(after) == Some(&offset);
        if on_boundary && (affinity == Affinity::Downstream || offset == 0) {
            after
        } else {
            after.saturating_sub(1)
        }
    }

    /// Keeps a hit-tested offset inside `row` and says which side it is on.
    pub fn place(&self, row: usize, offset: usize) -> (usize, Affinity) {
        let offset = offset.clamp(self.start(row), self.end(row));
        let affinity = if offset == self.end(row) && row + 1 < self.count() {
            Affinity::Upstream
        } else {
            Affinity::Downstream
        };
        (offset, affinity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_boundary_belongs_to_the_row_the_affinity_names() {
        let rows = Rows::new([10, 20], 25);
        assert_eq!(rows.row_of(10, Affinity::Upstream), 0);
        assert_eq!(rows.row_of(10, Affinity::Downstream), 1);
        assert_eq!(rows.row_of(0, Affinity::Upstream), 0);
        assert_eq!(rows.row_of(15, Affinity::Upstream), 1);
        assert_eq!(rows.row_of(25, Affinity::Downstream), 2);
    }

    #[test]
    fn a_hit_stays_on_the_clicked_row() {
        let rows = Rows::new([10, 20], 25);
        for row in 0..rows.count() {
            for hit in 0..=25 {
                let (offset, affinity) = rows.place(row, hit);
                assert_eq!(rows.row_of(offset, affinity), row, "row {row}, hit {hit}");
            }
        }
    }

    #[test]
    fn an_empty_line_has_one_row() {
        let rows = Rows::new([], 0);
        assert_eq!(rows.count(), 1);
        assert_eq!(rows.row_of(0, Affinity::Downstream), 0);
    }
}
