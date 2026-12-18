//! Shaping single lines, and where the visible ones sit on screen.

use std::ops::Range;

use gpui::{
    Bounds, Font, FontStyle, FontWeight, Pixels, Point, SharedString, StrikethroughStyle, TextRun,
    UnderlineStyle, Window, WrappedLine, font, point, px, rgb, size,
};

use super::display::DisplayMap;
use super::rows::{Affinity, Rows};
use crate::document::buffer::Buffer;
use crate::document::markdown::{Ink, Style, opening_fence, style_line};
use crate::storage::settings::Settings;
use crate::theme;

/// What it takes to shape a line, fixed for one window size.
#[derive(Clone)]
pub struct Metrics {
    pub font: Font,
    pub font_size: Pixels,
    pub line_height: Pixels,
    /// Width of the writing column.
    pub width: Pixels,
    /// Focus mode.
    pub focus: bool,
    pub typewriter: bool,
}

impl Metrics {
    pub fn new(window_width: Pixels, settings: &Settings, window: &Window) -> Self {
        let face = font(SharedString::from(settings.font.clone()));
        let font_size = px(theme::FONT_SIZE * settings.zoom);
        let text_system = window.text_system();
        let font_id = text_system.resolve_font(&face);
        let natural =
            text_system.ascent(font_id, font_size) + text_system.descent(font_id, font_size).abs();
        let advance = text_system
            .ch_advance(font_id, font_size)
            .unwrap_or(font_size * 0.6);
        // As wide as asked for, giving way only to the window.
        let width = (advance * settings.column as f32)
            .min(window_width - px(48.))
            .max(px(1.));
        Self {
            font: face,
            font_size,
            line_height: (natural * theme::LINE_HEIGHT).round(),
            width,
            focus: settings.focus,
            typewriter: settings.typewriter,
        }
    }

    /// Shapes line `index` as it is to be drawn. `bright` is the lines focus
    /// mode leaves undimmed, or `None` when it is off.
    pub fn shape(
        &self,
        buffer: &Buffer,
        index: usize,
        bright: Option<&Range<usize>>,
        window: &Window,
    ) -> Line {
        let (start, source) = buffer.line(index);
        let end = start + source.len();
        let caret = (start..=end)
            .contains(&buffer.head())
            .then(|| buffer.head() - start);
        let fence = buffer.fence_before(index);
        // Part of a fenced block, its opening and closing lines included.
        let block = fence.is_some() || opening_fence(&source).is_some();
        let styled = style_line(&source, fence, caret);
        let map = DisplayMap::new(source.len(), styled.hidden);
        let text = map.visible(&source);
        // The part of the composing text that falls on this line, as drawn.
        let composing = buffer.marked().map_or(0..0, |m| {
            map.to_display(m.start.clamp(start, end) - start)
                ..map.to_display(m.end.clamp(start, end) - start)
        });
        let dimmed = bright.is_some_and(|lines| !lines.contains(&index));

        // Runs of bytes that look alike.
        let mut looks: Vec<(usize, Style, bool)> = Vec::new();
        for i in 0..text.len() {
            let style = styled.styles[map.to_source_byte(i)];
            let underlined = composing.contains(&i);
            match looks.last_mut() {
                Some((len, s, u)) if *s == style && *u == underlined => *len += 1,
                _ => looks.push((1, style, underlined)),
            }
        }
        let runs: Vec<TextRun> = looks
            .into_iter()
            .map(|(len, mut style, composing)| {
                // A block's panel is painted whole, not behind each run.
                style.code &= !block;
                self.run(len, style, composing, dimmed)
            })
            .collect();

        let shaped = window
            .text_system()
            .shape_text(
                SharedString::from(text),
                self.font_size,
                &runs,
                Some(self.width),
                None,
            )
            .ok()
            .and_then(|lines| lines.into_iter().next())
            .unwrap_or_default();
        let mut line = Line::new(index, start, map, shaped);
        line.panel = block && !dimmed;
        line
    }

    fn run(&self, len: usize, style: Style, composing: bool, dimmed: bool) -> TextRun {
        let color = rgb(match style.ink {
            _ if dimmed => theme::MUTED,
            Ink::Text => theme::TEXT,
            Ink::Marker => theme::MUTED,
            Ink::Link => theme::ACCENT,
            Ink::Quote => theme::QUOTE,
        });
        let mut font = self.font.clone();
        if style.bold {
            font.weight = FontWeight::BOLD;
        }
        if style.italic {
            font.style = FontStyle::Italic;
        }
        TextRun {
            len,
            font,
            color: color.into(),
            background_color: (style.code && !dimmed).then(|| rgb(theme::CODE_BACKGROUND).into()),
            underline: (style.underline || composing).then(|| UnderlineStyle {
                thickness: px(1.),
                color: None,
                wavy: false,
            }),
            strikethrough: style.strike.then(|| StrikethroughStyle {
                thickness: px(1.),
                color: None,
            }),
        }
    }
}

/// One logical line, shaped.
pub struct Line {
    pub index: usize,
    /// Byte offset of the line in the document.
    pub start: usize,
    /// From the line's source to what `shaped` holds.
    pub map: DisplayMap,
    /// In offsets of the drawn text.
    pub rows: Rows,
    pub shaped: WrappedLine,
    /// Sits on a code block's panel, which spans the column.
    pub panel: bool,
}

impl Line {
    fn new(index: usize, start: usize, map: DisplayMap, shaped: WrappedLine) -> Self {
        let wraps = shaped
            .wrap_boundaries()
            .iter()
            .map(|b| shaped.runs()[b.run_ix].glyphs[b.glyph_ix].index);
        let rows = Rows::new(wraps, shaped.len());
        Self {
            index,
            start,
            map,
            rows,
            shaped,
            panel: false,
        }
    }

    /// Document offset just before the line's newline.
    pub fn end(&self) -> usize {
        self.start + self.map.source_len()
    }

    pub fn height(&self, line_height: Pixels) -> Pixels {
        line_height * self.rows.count() as f32
    }

    /// Horizontal position of the drawn offset `local` on `row`.
    pub fn x(&self, row: usize, local: usize) -> Pixels {
        let layout = &self.shaped.unwrapped_layout;
        layout.x_for_index(local) - layout.x_for_index(self.rows.start(row))
    }

    /// The row and x of a document offset on this line.
    pub fn locate(&self, offset: usize, affinity: Affinity) -> (usize, Pixels) {
        let local = self.map.to_display(offset - self.start);
        let row = self.rows.row_of(local, affinity);
        (row, self.x(row, local))
    }

    /// The document offset of the drawn offset `local`.
    pub fn offset(&self, local: usize) -> usize {
        self.start + self.map.to_source(local)
    }

    /// The drawn character under `x` on `row`, if there is one there.
    pub fn char_at(&self, row: usize, x: Pixels) -> Option<usize> {
        let layout = &self.shaped.unwrapped_layout;
        let from = layout.x_for_index(self.rows.start(row));
        let to = layout.x_for_index(self.rows.end(row));
        if x < px(0.) || x >= to - from {
            return None;
        }
        layout.index_for_x(x + from)
    }

    /// The document offset on `row` nearest to `x`.
    pub fn hit(&self, row: usize, x: Pixels) -> (usize, Affinity) {
        let layout = &self.shaped.unwrapped_layout;
        let x = x.max(px(0.)) + layout.x_for_index(self.rows.start(row));
        let (local, affinity) = self.rows.place(row, layout.closest_index_for_x(x));
        (self.offset(local), affinity)
    }
}

/// The lines on screen, as last laid out.
pub struct Frame {
    pub metrics: Metrics,
    /// The writing column as far as it shows, in window coordinates.
    pub bounds: Bounds<Pixels>,
    /// Each with its top relative to `bounds`; never empty.
    pub lines: Vec<(Pixels, Line)>,
}

impl Frame {
    /// Top left of the caret at `offset`, if its line is on screen.
    pub fn position(&self, offset: usize, affinity: Affinity) -> Option<Point<Pixels>> {
        let i = self.lines.partition_point(|(_, l)| l.start <= offset);
        let (top, line) = self.lines.get(i.checked_sub(1)?)?;
        if offset > line.end() {
            return None;
        }
        let (row, x) = line.locate(offset, affinity);
        Some(point(x, *top + self.metrics.line_height * row as f32))
    }

    /// The line and drawn character right under a window position.
    pub fn char_under(&self, position: Point<Pixels>) -> Option<(&Line, usize)> {
        let at = position - self.bounds.origin;
        let i = self.lines.partition_point(|(top, _)| *top <= at.y);
        let (top, line) = self.lines.get(i.checked_sub(1)?)?;
        let row = ((at.y - *top) / self.metrics.line_height) as usize;
        if row >= line.rows.count() {
            return None;
        }
        Some((line, line.char_at(row, at.x)?))
    }

    /// The caret position nearest a point in window coordinates.
    pub fn hit(&self, position: Point<Pixels>) -> (usize, Affinity) {
        let at = position - self.bounds.origin;
        let i = self.lines.partition_point(|(top, _)| *top <= at.y);
        let (top, line) = &self.lines[i.saturating_sub(1)];
        let row = ((at.y - *top).max(px(0.)) / self.metrics.line_height) as usize;
        line.hit(row.min(line.rows.count() - 1), at.x)
    }

    /// One rectangle per visible row covered by `range`, in window coordinates.
    pub fn rects(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let mut rects = Vec::new();
        for (top, line) in &self.lines {
            let end = line.end();
            if range.end <= line.start || range.start > end {
                continue;
            }
            // The selected part of the line, in offsets of the drawn text.
            let local = |offset: usize| {
                line.map
                    .to_display(offset.clamp(line.start, end) - line.start)
            };
            for row in 0..line.rows.count() {
                let from = line.rows.start(row).max(local(range.start));
                let to = line.rows.end(row).min(local(range.end));
                // A selected line break shows as a narrow block past the text.
                let newline = row + 1 == line.rows.count() && range.start <= end && range.end > end;
                if from > to || (from == to && !newline) {
                    continue;
                }
                let left = line.x(row, from);
                let mut width = line.x(row, to) - left;
                if newline {
                    width += px(8.);
                }
                let y = *top + self.metrics.line_height * row as f32;
                rects.push(Bounds::new(
                    self.bounds.origin + point(left, y),
                    size(width, self.metrics.line_height),
                ));
            }
        }
        rects
    }
}
