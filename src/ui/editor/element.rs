//! Shapes the document to the column width and paints it.

use gpui::{
    App, Bounds, Element, ElementId, ElementInputHandler, Entity, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, SharedString, Style, TextAlign, TextRun, UnderlineStyle,
    Window, fill, font, point, px, relative, rgb, size,
};

use super::Editor;
use super::layout::{Layout, Line};
use crate::theme;

pub struct EditorElement {
    pub editor: Entity<Editor>,
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Layout>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Layout> {
        let face = font(theme::FONT_FAMILY);
        let font_size = px(theme::FONT_SIZE);
        let text_system = window.text_system();
        let font_id = text_system.resolve_font(&face);
        let natural =
            text_system.ascent(font_id, font_size) + text_system.descent(font_id, font_size).abs();
        let line_height = (natural * theme::LINE_HEIGHT).round();
        let advance = text_system
            .ch_advance(font_id, font_size)
            .unwrap_or(font_size * 0.6);

        // omawrite's column: 65 characters, giving way in narrow windows.
        let window_width = bounds.size.width;
        let width = (advance * theme::COLUMN_CHARS)
            .min((window_width - advance * 20.).max(px(360.)))
            .min(window_width - px(48.))
            .max(px(1.));
        let top = (bounds.size.height * 0.05).max(px(42.));
        let column = Bounds::new(
            point(
                (bounds.left() + (window_width - width) / 2.).round(),
                bounds.top() + top,
            ),
            size(width, bounds.size.height - top),
        );

        let editor = self.editor.read(cx);
        let text = editor.buffer.text();
        let marked = editor.buffer.marked();

        let mut lines = Vec::new();
        let mut start = 0;
        let mut y = px(0.);
        for source in text.split('\n') {
            let run = |len: usize, composing: bool| TextRun {
                len,
                font: face.clone(),
                color: rgb(theme::TEXT).into(),
                background_color: None,
                underline: composing.then(|| UnderlineStyle {
                    thickness: px(1.),
                    color: None,
                    wavy: false,
                }),
                strikethrough: None,
            };
            let end = start + source.len();
            // The part of the composing text that falls on this line.
            let (from, to) = marked.as_ref().map_or((0, 0), |m| {
                (
                    m.start.clamp(start, end) - start,
                    m.end.clamp(start, end) - start,
                )
            });
            let runs = [
                run(from, false),
                run(to - from, true),
                run(source.len() - to, false),
            ];
            let shaped = window
                .text_system()
                .shape_text(
                    SharedString::from(source.to_owned()),
                    font_size,
                    &runs,
                    Some(width),
                    None,
                )
                .ok()
                .and_then(|lines| lines.into_iter().next())
                .unwrap_or_default();
            let line = Line::new(start, y, shaped);
            y += line_height * line.rows.count() as f32;
            lines.push(line);
            start = end + 1;
        }

        Some(Layout {
            bounds: column,
            line_height,
            lines,
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        prepaint: &mut Option<Layout>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(layout) = prepaint.take() else {
            return;
        };
        let editor = self.editor.read(cx);
        let focus = editor.focus_handle.clone();
        let selection = editor.buffer.selection();
        let caret = layout.position(editor.buffer.head(), editor.affinity);
        let empty = editor.buffer.is_empty();

        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );

        for rect in layout.rects(selection) {
            window.paint_quad(fill(rect, rgb(theme::SELECTION)));
        }

        for line in &layout.lines {
            let origin = layout.bounds.origin + point(px(0.), line.top);
            if let Err(error) = line.shaped.paint(
                origin,
                layout.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            ) {
                eprintln!("nagi: could not paint text: {error}");
            }
        }

        if focus.is_focused(window) {
            window.paint_quad(fill(
                Bounds::new(
                    layout.bounds.origin + caret,
                    size(px(1.5), layout.line_height),
                ),
                rgb(theme::TEXT),
            ));
        } else if empty {
            let placeholder = SharedString::from("# Start writing");
            let run = TextRun {
                len: placeholder.len(),
                font: font(theme::FONT_FAMILY),
                color: rgb(theme::MUTED).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let shaped =
                window
                    .text_system()
                    .shape_line(placeholder, px(theme::FONT_SIZE), &[run], None);
            if let Err(error) = shaped.paint(
                layout.bounds.origin,
                layout.line_height,
                TextAlign::Left,
                None,
                window,
                cx,
            ) {
                eprintln!("nagi: could not paint text: {error}");
            }
        }

        self.editor
            .update(cx, |editor, _| editor.layout = Some(layout));
    }
}
