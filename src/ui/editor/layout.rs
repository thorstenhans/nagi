//! Where every part of the document sits, as last painted.

use std::ops::Range;

use gpui::{Bounds, Pixels, Point, WrappedLine, point, px, size};

use super::rows::{Affinity, Rows};

pub struct Line {
    /// Byte offset of the line in the document.
    pub start: usize,
    /// Top of the line, relative to the column.
    pub top: Pixels,
    pub rows: Rows,
    pub shaped: WrappedLine,
}

impl Line {
    pub fn new(start: usize, top: Pixels, shaped: WrappedLine) -> Self {
        let wraps = shaped
            .wrap_boundaries()
            .iter()
            .map(|b| shaped.runs()[b.run_ix].glyphs[b.glyph_ix].index);
        let rows = Rows::new(wraps, shaped.len());
        Self {
            start,
            top,
            rows,
            shaped,
        }
    }

    /// Horizontal position of `local` on `row`.
    pub fn x(&self, row: usize, local: usize) -> Pixels {
        let layout = &self.shaped.unwrapped_layout;
        layout.x_for_index(local) - layout.x_for_index(self.rows.start(row))
    }
}

pub struct Layout {
    /// The column, in window coordinates.
    pub bounds: Bounds<Pixels>,
    pub line_height: Pixels,
    pub lines: Vec<Line>,
}

impl Layout {
    fn line_of(&self, offset: usize) -> &Line {
        let i = self.lines.partition_point(|l| l.start <= offset);
        &self.lines[i.saturating_sub(1)]
    }

    /// Top left of the caret at `offset`, relative to the column.
    pub fn position(&self, offset: usize, affinity: Affinity) -> Point<Pixels> {
        let line = self.line_of(offset);
        let local = (offset - line.start).min(line.shaped.len());
        let row = line.rows.row_of(local, affinity);
        point(line.x(row, local), line.top + self.line_height * row as f32)
    }

    /// The caret position nearest a point relative to the column.
    pub fn hit(&self, at: Point<Pixels>) -> (usize, Affinity) {
        let i = self.lines.partition_point(|l| l.top <= at.y);
        let line = &self.lines[i.saturating_sub(1)];
        let row = ((at.y - line.top).max(px(0.)) / self.line_height) as usize;
        let row = row.min(line.rows.count() - 1);
        let layout = &line.shaped.unwrapped_layout;
        let x = at.x.max(px(0.)) + layout.x_for_index(line.rows.start(row));
        let (local, affinity) = line.rows.place(row, layout.closest_index_for_x(x));
        (line.start + local, affinity)
    }

    /// One rectangle per visual row covered by `range`, in window coordinates.
    pub fn rects(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let mut rects = Vec::new();
        for line in &self.lines {
            let end = line.start + line.shaped.len();
            if range.end <= line.start || range.start > end {
                continue;
            }
            for row in 0..line.rows.count() {
                let from = (line.start + line.rows.start(row)).max(range.start);
                let to = (line.start + line.rows.end(row)).min(range.end);
                // A selected line break shows as a narrow block past the text.
                let newline = row + 1 == line.rows.count() && range.start <= end && range.end > end;
                if from > to || (from == to && !newline) {
                    continue;
                }
                let left = line.x(row, from - line.start);
                let mut width = line.x(row, to - line.start) - left;
                if newline {
                    width += px(8.);
                }
                let y = line.top + self.line_height * row as f32;
                rects.push(Bounds::new(
                    self.bounds.origin + point(left, y),
                    size(width, self.line_height),
                ));
            }
        }
        rects
    }
}
