//! Lays out the visible lines and paints them.

use gpui::{
    App, Bounds, ContentMask, DispatchPhase, Element, ElementId, ElementInputHandler, Entity,
    GlobalElementId, InspectorElementId, LayoutId, MouseButton, MouseMoveEvent, MouseUpEvent,
    Pixels, SharedString, Style, TextAlign, TextRun, UnderlineStyle, Window, fill, font, point, px,
    relative, rgb, size,
};

use super::Editor;
use crate::theme;
use crate::ui::prefs::Prefs;

/// How far a code block's panel reaches beyond the column on each side.
const PANEL_PADDING: f32 = 12.;

pub struct EditorElement {
    pub editor: Entity<Editor>,
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
    ) {
        let settings = cx.global::<Prefs>().0.clone();
        self.editor
            .update(cx, |editor, _| editor.lay_out(bounds, &settings, window));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let editor = self.editor.read(cx);
        let focus = editor.focus_handle.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );

        // A drag carries on outside the window, so listen to the window.
        let target = self.editor.clone();
        window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble {
                target.update(cx, |editor, cx| editor.drag(e.position, cx));
            }
        });
        let target = self.editor.clone();
        window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                target.update(cx, |editor, _| editor.end_drag());
            }
        });

        // Taken out while painting, which needs `cx` to itself.
        let settings = cx.global::<Prefs>().0.clone();
        let Some((frame, selection, caret, empty, matches, thumb, misspelled)) =
            self.editor.update(cx, |editor, _| {
                let thumb = (editor.bar_until.is_some() || editor.bar_drag)
                    .then(|| editor.thumb())
                    .flatten();
                let frame = editor.frame.take()?;
                let caret = frame.position(editor.buffer.head(), editor.affinity);
                let matches = editor.visible_matches(&frame);
                let selection = editor.buffer.selection();
                let empty = editor.buffer.is_empty();
                let misspelled = if settings.spelling {
                    editor.visible_misspellings(&frame, &settings.spelling_language)
                } else {
                    Vec::new()
                };
                Some((frame, selection, caret, empty, matches, thumb, misspelled))
            })
        else {
            return;
        };
        let line_height = frame.metrics.line_height;
        // Text scrolls out of sight before reaching the window's edges.
        let clip = Bounds::new(
            point(bounds.left(), frame.bounds.top()),
            size(bounds.size.width, frame.bounds.size.height),
        );
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            // Code blocks first, a little wider than the text for padding.
            for (top, line) in frame.lines.iter().filter(|(_, l)| l.panel) {
                let origin = frame.bounds.origin + point(-px(PANEL_PADDING), *top);
                let width = frame.metrics.width + px(PANEL_PADDING * 2.);
                window.paint_quad(fill(
                    Bounds::new(origin, size(width, line.height(line_height))),
                    rgb(theme::CODE_BACKGROUND),
                ));
            }
            for (top, line) in &frame.lines {
                let origin = frame.bounds.origin + point(px(0.), *top);
                if let Err(error) = line.shaped.paint_background(
                    origin,
                    line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                ) {
                    eprintln!("nagi: could not paint code background: {error}");
                }
            }
            for rect in frame.rects(selection) {
                window.paint_quad(fill(rect, rgb(theme::SELECTION)));
            }

            // Over the selection, so that the current match stands out.
            for (range, current) in &matches {
                let color = if *current {
                    theme::CURRENT_MATCH
                } else {
                    theme::MATCH
                };
                for rect in frame.rects(range.clone()) {
                    window.paint_quad(fill(rect, rgb(color)));
                }
            }

            for (top, line) in &frame.lines {
                let origin = frame.bounds.origin + point(px(0.), *top);
                if let Err(error) =
                    line.shaped
                        .paint(origin, line_height, TextAlign::Left, None, window, cx)
                {
                    eprintln!("nagi: could not paint text: {error}");
                }
            }

            let wave = UnderlineStyle {
                color: Some(rgb(theme::MISSPELLED).into()),
                thickness: px(1.),
                wavy: true,
            };
            for range in &misspelled {
                for rect in frame.rects(range.clone()) {
                    let under = point(rect.left(), rect.bottom() - rect.size.height * 0.18);
                    window.paint_underline(under, rect.size.width, &wave);
                }
            }

            if focus.is_focused(window) {
                if let Some(at) = caret {
                    window.paint_quad(fill(
                        Bounds::new(frame.bounds.origin + at, size(px(1.5), line_height)),
                        rgb(theme::TEXT),
                    ));
                }
            } else if empty && let Some((top, _)) = frame.lines.first() {
                let placeholder = SharedString::from("# Start writing");
                let run = TextRun {
                    len: placeholder.len(),
                    font: font(theme::FONT_FAMILY),
                    color: rgb(theme::MUTED).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_line(
                    placeholder,
                    frame.metrics.font_size,
                    &[run],
                    None,
                );
                let origin = frame.bounds.origin + point(px(0.), *top);
                if let Err(error) =
                    shaped.paint(origin, line_height, TextAlign::Left, None, window, cx)
                {
                    eprintln!("nagi: could not paint text: {error}");
                }
            }
        });
        if let Some((top, height)) = thumb {
            window.paint_quad(fill(
                Bounds::new(
                    point(bounds.right() - px(8.), frame.bounds.top() + top),
                    size(px(4.), height),
                ),
                rgb(theme::MUTED),
            ));
        }
        self.editor
            .update(cx, |editor, _| editor.frame = Some(frame));
    }
}
