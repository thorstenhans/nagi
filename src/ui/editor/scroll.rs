//! Where the view is in the document.
//!
//! The position is a line and a distance into it rather than a distance from
//! the top, so only the lines on screen ever need to be laid out. `height`
//! gives the laid-out height of a line.

/// The viewport's top edge is `offset` below the top of `line`. At the first
/// line a negative offset is the blank inset above the text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroll {
    pub line: usize,
    pub offset: f32,
}

pub struct View {
    pub lines: usize,
    pub height: f32,
    /// Blank space above the first line.
    pub top_inset: f32,
    /// Blank space that can be scrolled into view below the last line.
    pub bottom_space: f32,
}

impl Scroll {
    pub fn top(view: &View) -> Self {
        Self {
            line: 0,
            offset: -view.top_inset,
        }
    }

    /// Moves to the line the top edge is in and stays within the document.
    pub fn settle(&mut self, view: &View, height: &mut impl FnMut(usize) -> f32) {
        self.line = self.line.min(view.lines - 1);
        self.walk(view, height);

        // Not past the end: pull back if less than a screen is left below.
        let mut below = view.bottom_space - self.offset;
        let mut line = self.line;
        while below < view.height && line < view.lines {
            below += height(line);
            line += 1;
        }
        if below < view.height {
            self.offset -= view.height - below;
            self.walk(view, height);
        }

        if self.line == 0 {
            self.offset = self.offset.max(-view.top_inset);
        }
    }

    fn walk(&mut self, view: &View, height: &mut impl FnMut(usize) -> f32) {
        while self.offset < 0. && self.line > 0 {
            self.line -= 1;
            self.offset += height(self.line);
        }
        while self.line + 1 < view.lines {
            let h = height(self.line);
            if self.offset < h {
                break;
            }
            self.offset -= h;
            self.line += 1;
        }
    }

    /// Puts a caret `top` below the start of `line` in the middle of the view.
    pub fn center(
        &mut self,
        view: &View,
        line: usize,
        top: f32,
        caret: f32,
        height: &mut impl FnMut(usize) -> f32,
    ) {
        *self = Self {
            line,
            offset: top - (view.height - caret) / 2.,
        };
        self.settle(view, height);
    }

    /// Scrolls no further than needed to show a caret `top` below the start
    /// of `line`, keeping `margin` clear around it.
    pub fn reveal(
        &mut self,
        view: &View,
        line: usize,
        top: f32,
        caret: f32,
        margin: f32,
        height: &mut impl FnMut(usize) -> f32,
    ) {
        let lowest = view.height - margin - caret;
        // The caret's distance below the top edge, or past `lowest`.
        let mut y = top - self.offset;
        let mut above = self.line;
        while above < line && y <= lowest {
            y += height(above);
            above += 1;
        }

        if line < self.line || y < margin {
            *self = Self {
                line,
                offset: top - margin,
            };
        } else if y > lowest {
            *self = Self {
                line,
                offset: top - lowest,
            };
        }
        self.settle(view, height);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: View = View {
        lines: 100,
        height: 100.,
        top_inset: 10.,
        bottom_space: 50.,
    };

    /// Lines alternate between one row and three.
    fn height(line: usize) -> f32 {
        if line.is_multiple_of(2) { 20. } else { 60. }
    }

    fn settled(line: usize, offset: f32) -> Scroll {
        let mut s = Scroll { line, offset };
        s.settle(&VIEW, &mut height);
        s
    }

    #[test]
    fn scrolling_moves_across_lines_both_ways() {
        assert_eq!(
            settled(0, 85.),
            Scroll {
                line: 2,
                offset: 5.
            }
        );
        assert_eq!(
            settled(2, -5.),
            Scroll {
                line: 1,
                offset: 55.
            }
        );
    }

    #[test]
    fn stops_at_the_top_inset_and_below_the_last_line() {
        assert_eq!(settled(3, -500.), Scroll::top(&VIEW));
        // The last line is 60 tall and 50 may be left below it.
        assert_eq!(
            settled(99, 500.),
            Scroll {
                line: 99,
                offset: 10.
            }
        );
    }

    #[test]
    fn a_short_document_does_not_scroll() {
        let view = View { lines: 1, ..VIEW };
        let mut s = Scroll {
            line: 0,
            offset: 40.,
        };
        s.settle(&view, &mut height);
        assert_eq!(s, Scroll::top(&view));
    }

    #[test]
    fn centering_works_at_both_ends_given_the_room() {
        let view = View {
            top_inset: 40.,
            bottom_space: 50.,
            ..VIEW
        };
        let mut s = Scroll {
            line: 9,
            offset: 0.,
        };
        s.center(&view, 0, 0., 20., &mut height);
        assert_eq!(
            s,
            Scroll {
                line: 0,
                offset: -40.
            }
        );
        // A caret on line 10 starts 40 from the top of the 100 high view.
        s.center(&view, 10, 0., 20., &mut height);
        assert_eq!(
            s,
            Scroll {
                line: 9,
                offset: 20.
            }
        );
    }

    #[test]
    fn reveal_moves_only_when_the_caret_is_outside_the_margins() {
        let mut s = Scroll {
            line: 10,
            offset: 0.,
        };
        s.reveal(&VIEW, 11, 0., 20., 20., &mut height);
        assert_eq!(
            s,
            Scroll {
                line: 10,
                offset: 0.
            }
        );

        // Far below: the caret ends up a margin above the bottom edge.
        s.reveal(&VIEW, 50, 0., 20., 20., &mut height);
        assert_eq!(
            s,
            Scroll {
                line: 49,
                offset: 0.
            }
        );

        // Far above: a margin below the top edge.
        s.reveal(&VIEW, 4, 0., 20., 20., &mut height);
        assert_eq!(
            s,
            Scroll {
                line: 3,
                offset: 40.
            }
        );
    }
}
