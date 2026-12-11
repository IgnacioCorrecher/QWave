use std::{
    cell::RefCell,
    ops::Range,
    rc::{Rc, Weak},
};

use gpui::{
    Bounds, ClickEvent, Context, Div, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Path, PathBuilder, PinchEvent, Pixels, Render, ScrollEvent, Stateful, Window,
    canvas, div, fill, hsla, linear_color_stop, linear_gradient, list, point, prelude::*, px,
    relative, rgb, size,
};

#[path = "icons.rs"]
mod icons;
use icons::Icon;

use super::{
    Change, Copy, Cut, DeleteSelection, Editor, Paste, Quit, Redo, SelectAll, SelectAllLanes,
    SilenceSelection, TogglePlayback, Track, TrimSelection, Undo, Waveform,
};

const BACKGROUND: u32 = 0x101010;
const TRAY_HEADER: f32 = 24.;
pub(super) fn row_height(minimized: bool) -> f32 {
    if minimized { 40. } else { 86. }
}
const PANEL: u32 = 0x191919;
const WELL: u32 = 0x121212;
const CONTROL: u32 = 0x232323;
const BORDER: u32 = 0x303030;
const CONTROL_EDGE: u32 = 0x707070;
const INK: u32 = 0xf3f3f3;
const MUTED: u32 = 0xababab;
const SECONDARY: u32 = 0x909090;

fn gutter(compact: bool) -> Pixels {
    px(if compact { 128. } else { 180. })
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = window.viewport_size().width < px(710.);
        let track = self.track.as_ref();
        self.file_actions(cx)
            .track_focus(&self.focus)
            .tab_group()
            .on_key_down(|event, window, cx| {
                let key = &event.keystroke;
                if key.key == "tab"
                    && !key.modifiers.platform
                    && !key.modifiers.control
                    && !key.modifiers.alt
                {
                    if key.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    cx.stop_propagation();
                }
            })
            .on_action(cx.listener(|editor, _: &SelectAllLanes, _, cx| editor.select_all_lanes(cx)))
            .on_action(
                cx.listener(|editor, _: &SilenceSelection, _, cx| {
                    editor.change(Change::Silence, cx)
                }),
            )
            .on_action(cx.listener(|editor, _: &Cut, _, cx| editor.change(Change::Cut, cx)))
            .on_action(cx.listener(|editor, _: &Copy, _, cx| editor.change(Change::Copy, cx)))
            .on_action(cx.listener(|editor, _: &Paste, _, cx| editor.change(Change::Paste, cx)))
            .on_action(
                cx.listener(|editor, _: &DeleteSelection, _, cx| editor.change(Change::Delete, cx)),
            )
            .on_action(
                cx.listener(|editor, _: &TrimSelection, _, cx| editor.change(Change::Trim, cx)),
            )
            .on_action(cx.listener(|editor, _: &Undo, _, cx| editor.history(false, cx)))
            .on_action(cx.listener(|editor, _: &Redo, _, cx| editor.history(true, cx)))
            .on_action(cx.listener(|editor, _: &SelectAll, _, cx| editor.select_all(cx)))
            .on_action(cx.listener(|editor, _: &TogglePlayback, _, cx| editor.toggle_playback(cx)))
            .on_action(cx.listener(|editor, _: &Quit, window, cx| editor.close(window, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(INK))
            .text_size(px(13.))
            .child(self.titlebar(track, compact, window.is_fullscreen(), cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(self.workspace(track, compact, cx))
                    .child(self.transport(track, compact, cx))
                    .when_some(self.error.clone(), |el, error| {
                        el.child(
                            div()
                                .mt_2()
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(CONTROL_EDGE))
                                .bg(rgb(CONTROL))
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .child(error),
                        )
                    }),
            )
    }
}

impl Editor {
    fn titlebar(
        &self,
        track: Option<&Track>,
        compact: bool,
        fullscreen: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let drag_region = || {
            div().on_mouse_down(MouseButton::Left, move |event, window, _| {
                if fullscreen {
                    return;
                }
                if event.click_count == 2 {
                    window.titlebar_double_click();
                } else {
                    window.start_window_move();
                }
            })
        };
        let name = match track {
            Some(track) if self.is_modified() => format!("{}  •", track.name),
            Some(track) => track.name.clone(),
            None => "Project studio".into(),
        };

        div()
            .flex()
            .flex_none()
            .h(px(44.))
            .bg(rgb(BACKGROUND))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .w(gutter(compact))
                    // AppKit owns the traffic lights at the left of the titlebar.
                    .when(!fullscreen, |el| el.pl(px(80.)))
                    .child(drag_region().flex_1()),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .mt(px(5.))
                    .rounded_t_md()
                    .bg(rgb(if track.is_some() { PANEL } else { WELL }))
                    .child(
                        drag_region()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .px_3()
                            .gap_2()
                            .child(signal(&[5., 10., 15., 9., 5.], 2., 1., MUTED))
                            .child(label("qwave"))
                            .child(label("/"))
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name),
                            ),
                    )
                    .when_some(track, |el, track| {
                        el.child(self.zoom_controls(track, compact, cx))
                    }),
            )
    }

    fn edit_bar(&self, track: &Track, cx: &mut Context<Self>) -> Div {
        let ready = !self.is_busy();
        let selection = track.selection.is_some() && ready && self.selected_count() > 0;
        let trim = selection
            && track
                .selection
                .as_ref()
                .is_some_and(|range| *range != (0..track.audio.info().frames));
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .flex_wrap()
            .py_1()
            .px_3()
            .border_b_1()
            .border_color(rgb(BORDER))
            .bg(rgb(PANEL))
            .child(
                button("undo", Icon::Undo, ready && self.can_undo(), false).on_click(
                    cx.listener(|editor, _: &ClickEvent, _, cx| editor.history(false, cx)),
                ),
            )
            .child(
                button("redo", Icon::Redo, ready && self.can_redo(), false).on_click(
                    cx.listener(|editor, _: &ClickEvent, _, cx| editor.history(true, cx)),
                ),
            )
            .child(div().mx_2().w(px(1.)).h(px(18.)).bg(rgb(BORDER)))
            .children(
                [
                    ("cut", Icon::Cut, Change::Cut, selection),
                    ("copy", Icon::Copy, Change::Copy, selection),
                    (
                        "paste",
                        Icon::Paste,
                        Change::Paste,
                        ready && self.can_paste(),
                    ),
                    ("delete", Icon::Delete, Change::Delete, selection),
                    ("trim", Icon::Trim, Change::Trim, trim),
                    ("silence", Icon::Silence, Change::Silence, selection),
                ]
                .into_iter()
                .map(|(id, name, change, enabled)| {
                    button(id, name, enabled, false).on_click(
                        cx.listener(move |editor, _: &ClickEvent, _, cx| editor.change(change, cx)),
                    )
                }),
            )
            .child(div().flex_1())
            .child(
                button("select-lanes", Icon::AllLanes, ready, false).on_click(
                    cx.listener(|editor, _: &ClickEvent, _, cx| editor.select_all_lanes(cx)),
                ),
            )
            .child(
                button(
                    "select-all",
                    Icon::AllTime,
                    ready && track.audio.info().frames > 0,
                    false,
                )
                .on_click(cx.listener(|editor, _: &ClickEvent, _, cx| editor.select_all(cx))),
            )
    }

    fn workspace(&self, track: Option<&Track>, compact: bool, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(rgb(PANEL))
            .map(|el| match track {
                Some(track) => el
                    .child(self.edit_bar(track, cx))
                    .child(time_ruler(track, compact))
                    .child(self.chart(compact, cx)),
                None => el.child(self.placeholder()),
            })
    }

    fn zoom_controls(&self, track: &Track, compact: bool, cx: &mut Context<Self>) -> Div {
        let info = track.audio.info();
        let visible = &track.visible.range;
        let current = &track.requested;
        let can_zoom_out = !self.is_busy() && current.end - current.start < info.frames;
        let can_zoom_in = !self.is_busy() && current.end - current.start > 1;
        div()
            .flex_none()
            .flex()
            .items_center()
            .px_2()
            .gap_2()
            .child(label("Zoom"))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        button("zoom-out", Icon::ZoomOut, can_zoom_out, false).on_click(
                            cx.listener(|editor, _: &ClickEvent, _, cx| {
                                editor.zoom(0.5, 0.5, cx);
                            }),
                        ),
                    )
                    .child(
                        button("zoom-in", Icon::ZoomIn, can_zoom_in, false).on_click(cx.listener(
                            |editor, _: &ClickEvent, _, cx| {
                                editor.zoom(2.0, 0.5, cx);
                            },
                        )),
                    )
                    .child(
                        button("fit", Icon::Fit, can_zoom_out, false).on_click(cx.listener(
                            |editor, _: &ClickEvent, _, cx| {
                                if let Some(track) = &editor.track {
                                    editor.view(0..track.audio.info().frames, cx);
                                }
                            },
                        )),
                    ),
            )
            .when(!compact, |el| {
                el.child(
                    mono()
                        .min_w(px(50.))
                        .text_right()
                        .text_color(rgb(MUTED))
                        .child(format!(
                            "{:.1}×",
                            info.frames.max(1) as f64 / (visible.end - visible.start).max(1) as f64
                        )),
                )
            })
    }

    fn placeholder(&self) -> Div {
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_2()
            .overflow_hidden()
            .bg(rgb(WELL))
            .child(
                canvas(
                    |_, _, _| (),
                    |area, (), window, _| paint_grid(area, 4, window),
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(36.))
                    .rounded_lg()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(PANEL))
                    .child(signal(&[5., 9., 16., 21., 13., 7., 4.], 2., 2., MUTED)),
            )
            .child(
                div()
                    .text_size(px(18.))
                    .line_height(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if self.loading {
                        "Reading audio…"
                    } else {
                        "Open a project or audio file"
                    }),
            )
            .child(div().text_color(rgb(MUTED)).child(if self.loading {
                "Preparing the waveform."
            } else {
                "Choose Open or Import Audio from the File menu."
            }))
    }

    fn chart(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        let lanes = |minimized| {
            let editor = cx.entity();
            let state = if minimized {
                &self.minimized
            } else {
                &self.expanded
            };
            list(state.state.clone(), move |row, _, cx| {
                editor
                    .update(cx, |editor, cx| {
                        let group = if minimized {
                            &editor.minimized
                        } else {
                            &editor.expanded
                        };
                        editor.lane_row(*group.indices.get(row)?, compact, cx)
                    })
                    .unwrap_or_else(div)
                    .into_any_element()
            })
            .flex_1()
            .min_h_0()
            .w_full()
        };
        let count = self.minimized.indices.len();
        let mixed = !self.expanded.indices.is_empty();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .bg(rgb(WELL))
            .child(if mixed {
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(lanes(false))
            } else {
                div().flex_1().min_h_0()
            })
            .when(count > 0, |el| {
                el.child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .overflow_hidden()
                        .h(px(TRAY_HEADER + count as f32 * row_height(true)))
                        .max_h(relative(if mixed { 0.45 } else { 1.0 }))
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .h(px(TRAY_HEADER))
                                .border_t_1()
                                .border_color(rgb(CONTROL_EDGE))
                                .bg(rgb(CONTROL))
                                .px_2()
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("Minimized lanes · {count}"))
                                .child(div().flex_1())
                                .child(label("Included in mix")),
                        )
                        .child(lanes(true)),
                )
            })
    }

    fn lane_row(&self, index: usize, compact: bool, cx: &mut Context<Self>) -> Option<Div> {
        let project = self.project.as_ref()?;
        let lane = project.tracks().get(index)?;
        if self.timing.get().is_some() {
            self.timing_rows.set(self.timing_rows.get() + 1);
        }
        let track = self.track.as_ref()?;
        let id = lane.id;
        let selected = lane.selected;
        let collapsed = lane.collapsed;
        let height = row_height(collapsed);
        let bounds = Rc::clone(&self.chart_bounds);
        let waveform = Rc::clone(&track.visible);
        let cache = self.wave_cache.borrow_mut().entry(id).or_default().clone();
        let timing = Rc::clone(&self.timing);
        let timing_rows = Rc::clone(&self.timing_rows);
        let timing_ready = !self.loading;
        let selection = track.selection.clone();
        let cursor = track.cursor;
        let position = self.position;
        let ticks = ruler_ticks(&waveform.range, track.audio.info().sample_rate, compact);
        let name = lane.name.clone();
        let select = div()
            .id(("select-lane", id))
            .cursor_pointer()
            .flex()
            .min_w_0()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex_none()
                    .size(px(7.))
                    .rounded_full()
                    .bg(lane_color(id as usize)),
            )
            .child(div().truncate().child(name))
            .on_click(cx.listener(move |editor, event: &ClickEvent, _, cx| {
                editor.lane_action(
                    id,
                    "select",
                    event.modifiers().shift || event.modifiers().platform,
                    cx,
                )
            }));
        let ready = !self.is_busy();
        let toggle = button(
            ("collapse-lane", id),
            if collapsed {
                Icon::Restore
            } else {
                Icon::Minimize
            },
            ready,
            false,
        )
        .on_click(cx.listener(move |editor, _: &ClickEvent, window, cx| {
            editor.focus.focus(window, cx);
            editor.lane_action(id, "collapse", false, cx)
        }));
        let remove = button(("remove-lane", id), Icon::Remove, ready, false).on_click(cx.listener(
            move |editor, _: &ClickEvent, window, cx| {
                editor.focus.focus(window, cx);
                editor.lane_action(id, "remove", false, cx)
            },
        ));
        let header = div()
            .w(gutter(compact))
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .px_1()
            .bg(rgb(if selected { 0x343434 } else { PANEL }))
            .child(select.flex_1())
            .child(toggle)
            .child(remove);
        let row = div().w_full().flex().flex_none().h(px(height)).border_b_1().border_color(rgb(BORDER))
                    .child(header)
                    .child(div().relative().flex_1().min_w_0().overflow_hidden().cursor_crosshair()
                        .child(canvas(move |area, _, _| bounds.set(area), move |area, (), window, _| {
                            paint_waveform(area, &waveform, &cache, selection, cursor, position, &ticks, index, id as usize, window);
                            // Endpoint: first nonempty lane canvas painted after the input was chosen.
                            if timing_ready && area.size.width > px(0.) && area.size.height > px(0.) && waveform.peaks.get(index).is_some_and(|peaks| !peaks.is_empty()) && let Some(start) = timing.take() {
                                eprintln!("qwave timing: first waveform lane draw: {:.1} ms; row builds: {}", start.elapsed().as_secs_f64() * 1000., timing_rows.get());
                            }
                        }).absolute().inset_0())
                        .on_mouse_down(MouseButton::Left, cx.listener(|editor, event: &MouseDownEvent, window, cx| {
                            if !editor.is_busy() { editor.focus.focus(window, cx); editor.drag_anchor = if event.modifiers.shift { editor.track.as_ref().map(|t| t.cursor) } else { editor.frame_at(event.position.x) }; editor.select_to(event.position.x, cx); }
                        }))
                        .on_mouse_move(cx.listener(|editor, event: &MouseMoveEvent, _, cx| { if event.dragging() { editor.select_to(event.position.x, cx); } }))
                        .on_mouse_up(MouseButton::Left, cx.listener(end_selection))
                        .on_mouse_up_out(MouseButton::Left, cx.listener(end_selection))
                        .on_scroll(cx.listener(|editor, event: &ScrollEvent, _, cx| { let delta = event.delta.pixel_delta(px(28.)); let x = if event.modifiers.shift && delta.x == px(0.) { delta.y } else { delta.x }; if x != px(0.) && (event.modifiers.shift || delta.x.abs() > delta.y.abs()) && editor.pan(x, cx) { cx.stop_propagation(); } }))
                        .on_pinch(cx.listener(|editor, event: &PinchEvent, _, cx| { editor.zoom((1.0 + f64::from(event.delta)).clamp(0.5, 2.0), editor.chart_fraction(event.position.x), cx); })));
        Some(row)
    }

    fn transport(&self, track: Option<&Track>, compact: bool, cx: &mut Context<Self>) -> Div {
        let selection = track.and_then(|track| track.selection.as_ref());
        let sample_rate = track.map_or(1, |track| track.audio.info().sample_rate);
        let position = timecode(
            self.position
                .or_else(|| track.map(|track| track.cursor))
                .unwrap_or(0),
            sample_rate,
        );
        let duration = track.map_or_else(
            || "–:––.–––".into(),
            |track| timecode(track.audio.info().frames, sample_rate),
        );
        let status = if self.loading {
            "Loading"
        } else if self.editing {
            "Editing"
        } else if self.exporting {
            "Exporting"
        } else if self.playing {
            "Playing"
        } else if track.is_some() {
            "Ready"
        } else {
            "No file"
        };
        let playable = self.playing
            || (!self.is_busy() && track.is_some_and(|track| track.audio.info().frames > 0));
        let play_label = if self.playing {
            Icon::Stop
        } else if selection.is_some() {
            Icon::PlaySelection
        } else {
            Icon::Play
        };
        div()
            .flex_none()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .h(px(46.))
                    .px_3()
                    .bg(rgb(PANEL))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(button("play", play_label, playable, true).on_click(
                                cx.listener(|editor, _: &ClickEvent, _, cx| {
                                    editor.toggle_playback(cx)
                                }),
                            ))
                            .when(track.is_some() && !compact, |el| el.child(keycap("Space"))),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_2()
                            .pl_3()
                            .border_l_1()
                            .border_color(rgb(BORDER))
                            .child(mono().text_color(rgb(INK)).child(position))
                            .child(mono().text_color(rgb(SECONDARY)).child("/"))
                            .child(mono().text_color(rgb(MUTED)).child(duration)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().size(px(6.)).rounded_full().bg(rgb(if self.playing {
                                INK
                            } else {
                                SECONDARY
                            })))
                            .child(label(status)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(26.))
                    .px_3()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(11.))
                            .text_color(rgb(MUTED))
                            .truncate()
                            .child(if let Some(notice) = &self.notice {
                                notice.clone()
                            } else if let Some(range) = selection {
                                format!(
                                    "Selection  {} → {}  ·  {} frames",
                                    timecode(range.start, sample_rate),
                                    timecode(range.end, sample_rate),
                                    range.end - range.start
                                )
                            } else if let Some(track) = track {
                                format!("Cursor  ·  frame {}", track.cursor)
                            } else {
                                "Audio project".into()
                            }),
                    )
                    .when(!compact || track.is_some(), |el| {
                        el.child(
                            div()
                                .flex_none()
                                .text_size(px(11.))
                                .text_color(rgb(MUTED))
                                .child(if let Some(track) = track {
                                    let info = track.audio.info();
                                    format!(
                                        "{} Hz · {}-bit {} · {} ch · {} frames",
                                        info.sample_rate,
                                        info.bits_per_sample,
                                        if info.encoding == "pcm_float" {
                                            "float"
                                        } else {
                                            "PCM"
                                        },
                                        info.channels,
                                        info.frames
                                    )
                                } else {
                                    "⌘O to open a file".into()
                                }),
                        )
                    }),
            )
    }
}
fn label(text: &'static str) -> Div {
    div()
        .text_size(px(11.))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(MUTED))
        .child(text)
}

fn mono() -> Div {
    div()
        .font_family("Menlo")
        .text_size(px(11.))
        .line_height(px(16.))
}

fn keycap(text: &'static str) -> Div {
    mono()
        .px_1()
        .rounded_sm()
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(WELL))
        .text_color(rgb(MUTED))
        .child(text)
}

fn signal(heights: &[f32], bar_width: f32, gap: f32, color: u32) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(gap))
        .children(heights.iter().map(|&height| {
            div()
                .w(px(bar_width))
                .h(px(height))
                .rounded_full()
                .bg(rgb(color))
        }))
}

struct Hint(String);

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(rgb(CONTROL_EDGE))
            .bg(rgb(PANEL))
            .text_color(rgb(INK))
            .text_size(px(12.))
            .child(self.0.clone())
    }
}

struct ActionButton {
    element: Stateful<Div>,
    enabled: bool,
}

impl ActionButton {
    fn on_click(
        self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> Stateful<Div> {
        self.element.when(self.enabled, |el| el.on_click(handler))
    }
}

fn button(
    id: impl Into<gpui::ElementId>,
    icon: Icon,
    enabled: bool,
    primary: bool,
) -> ActionButton {
    let (name, shortcut, svg) = icon.details();
    let element = div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(name)
        .when(!enabled, |el| el.aria_description("Unavailable"))
        .when(!shortcut.is_empty(), |el| el.aria_keyshortcuts(shortcut))
        .tooltip(move |_, cx| {
            cx.new(|_| {
                Hint(if shortcut.is_empty() {
                    name.to_owned()
                } else {
                    format!("{name}  ·  {shortcut}")
                })
            })
            .into()
        })
        .when(enabled, |el| {
            el.tab_index(0)
                .focus_visible(|s| s.border_2().border_color(rgb(INK)))
        })
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(30.))
        .rounded_md()
        .border_1()
        .child(
            gpui::svg()
                .data(svg)
                .size(px(17.))
                .text_color(rgb(if !enabled {
                    SECONDARY
                } else if primary {
                    BACKGROUND
                } else {
                    INK
                })),
        )
        .when(!enabled, |el| {
            el.border_color(rgb(BORDER))
                .bg(rgb(PANEL))
                .text_color(rgb(SECONDARY))
        })
        .when(enabled && primary, |el| {
            el.cursor_pointer()
                .border_color(rgb(INK))
                .bg(rgb(INK))
                .text_color(rgb(BACKGROUND))
                .hover(|style| style.bg(rgb(0xdcdcdc)).border_color(rgb(0xdcdcdc)))
                .active(|style| style.bg(rgb(0xc5c5c5)).border_color(rgb(0xc5c5c5)))
        })
        .when(enabled && !primary, |el| {
            el.cursor_pointer()
                .border_color(rgb(CONTROL_EDGE))
                .bg(rgb(CONTROL))
                .hover(|style| style.bg(rgb(0x333333)).border_color(rgb(MUTED)))
                .active(|style| style.bg(rgb(0x3e3e3e)))
        });
    ActionButton { element, enabled }
}

fn lane_color(channel: usize) -> gpui::Hsla {
    const COLORS: [u32; 12] = [
        0x73ddfc, 0xffae85, 0xc3a3ff, 0xa2e993, 0xf9a8d4, 0xf3d573, 0x67e6c6, 0x91aaff, 0xff9595,
        0xd5e77b, 0xd0bda8, 0xe7a6fa,
    ];
    COLORS.get(channel).map_or_else(
        || hsla((channel as f32 * 0.618_034).fract(), 0.65, 0.69, 1.),
        |&color| rgb(color).into(),
    )
}

struct Tick {
    fraction: f32,
    label: Option<String>,
}

fn ruler_ticks(range: &Range<u64>, rate: u32, compact: bool) -> Vec<Tick> {
    let frames = range.end - range.start;
    if frames == 0 {
        return Vec::new();
    }
    let zoomed = frames as f64 / f64::from(rate) < 0.012;
    let unit = if zoomed { 1. } else { f64::from(rate) };
    let desired = frames as f64 / unit / if compact { 4. } else { 7. };
    let power = 10_f64.powf(desired.log10().floor());
    let step = [1., 2., 5., 10.]
        .into_iter()
        .map(|x| x * power)
        .find(|&x| x >= desired)
        .unwrap_or(10. * power);
    let major = (step * unit).round().max(1.) as u64;
    let minor = if major.is_multiple_of(5) {
        major / 5
    } else if major.is_multiple_of(2) {
        major / 2
    } else {
        major
    };
    let minimum = if compact { 0.14 } else { 0.102 };
    let mut previous_label = -1.;
    (range.start.div_ceil(minor) * minor..range.end)
        .step_by(minor as usize)
        .map(|frame| {
            let fraction = (frame - range.start) as f32 / frames as f32;
            let label = if frame.is_multiple_of(major)
                && fraction <= 1. - minimum * 0.9
                && fraction - previous_label >= minimum
            {
                previous_label = fraction;
                Some(if zoomed {
                    format!("{frame} fr")
                } else {
                    timecode(frame, rate)
                })
            } else {
                None
            };
            Tick { fraction, label }
        })
        .collect()
}

fn time_ruler(track: &Track, compact: bool) -> Div {
    let range = &track.visible.range;
    let rate = track.audio.info().sample_rate;
    div()
        .flex()
        .flex_none()
        .h(px(30.))
        .border_b_1()
        .border_color(rgb(BORDER))
        .bg(rgb(0x161616))
        .child(
            div()
                .w(gutter(compact))
                .flex_none()
                .flex()
                .items_center()
                .pl_3()
                .border_r_1()
                .border_color(rgb(BORDER))
                .child(mono().text_color(rgb(MUTED)).child(
                    if range.end - range.start < u64::from(rate) * 12 / 1000 {
                        "FRAME"
                    } else {
                        "TIME"
                    },
                )),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .overflow_hidden()
                .h_full()
                .children(ruler_ticks(range, rate, compact).into_iter().map(|tick| {
                    div()
                        .absolute()
                        .left(relative(tick.fraction))
                        .top_0()
                        .h_full()
                        .child(
                            div()
                                .absolute()
                                .bottom_0()
                                .w(px(1.))
                                .h(px(if tick.label.is_some() { 8. } else { 4. }))
                                .bg(rgb(if tick.label.is_some() {
                                    CONTROL_EDGE
                                } else {
                                    BORDER
                                })),
                        )
                        .when_some(tick.label, |el, text| {
                            el.child(
                                mono()
                                    .absolute()
                                    .top(px(3.))
                                    .left(px(4.))
                                    .whitespace_nowrap()
                                    .text_color(rgb(MUTED))
                                    .child(text),
                            )
                        })
                })),
        )
}

fn timecode(frame: u64, sample_rate: u32) -> String {
    format_timecode(frame, sample_rate, false)
}

fn format_timecode(frame: u64, sample_rate: u32, show_micros: bool) -> String {
    let rate = u64::from(sample_rate);
    let seconds = frame / rate;
    let precision = if show_micros { 6 } else { 3 };
    let fraction = frame % rate * 10_u64.pow(precision) / rate;
    format!(
        "{:02}:{:02}.{fraction:0width$}",
        seconds / 60,
        seconds % 60,
        width = precision as usize,
    )
}

fn end_selection(
    editor: &mut Editor,
    event: &MouseUpEvent,
    _: &mut Window,
    cx: &mut Context<Editor>,
) {
    editor.select_to(event.position.x, cx);
    editor.drag_anchor = None;
}

fn paint_grid(area: Bounds<Pixels>, divisions: usize, window: &mut Window) {
    let width = f32::from(area.size.width);
    let height = f32::from(area.size.height);
    for line in 1..divisions * 2 {
        let color = if line % 2 == 0 { 0x2a2a2a } else { 0x1e1e1e };
        window.paint_quad(fill(
            Bounds::new(
                area.origin
                    + point(
                        px((width * line as f32 / (2 * divisions) as f32).floor()),
                        px(0.),
                    ),
                size(px(1.), px(height)),
            ),
            rgb(color),
        ));
    }
    for line in [0.25, 0.75] {
        window.paint_quad(fill(
            Bounds::new(
                area.origin + point(px(0.), px((height * line).floor())),
                size(px(width), px(1.)),
            ),
            rgb(0x202020),
        ));
    }
}

#[derive(Default)]
pub(super) struct WaveCache {
    waveform: Weak<Waveform>,
    area: Bounds<Pixels>,
    lanes: Vec<Option<LanePaths>>,
}

struct LanePaths {
    outline: Option<Path>,
    envelope: Option<Path>,
    dot: Option<Bounds<Pixels>>,
}

fn lane_paths(area: Bounds<Pixels>, peaks: &[qwave::Peak], mid: f32, amplitude: f32) -> LanePaths {
    let width = f32::from(area.size.width);
    let columns = (width.ceil() as usize).min(peaks.len());
    let to_point = |x, y| area.origin + point(px(x), px(y));
    let mut result = LanePaths {
        outline: None,
        envelope: None,
        dot: None,
    };
    if columns == 0 {
        return result;
    }
    let step = width / columns as f32;
    let mut top = Vec::with_capacity(columns + 2);
    let mut bottom = Vec::with_capacity(columns + 2);
    let sparse = columns < (width / 6.) as usize;
    for column in 0..columns {
        let start = column * peaks.len() / columns;
        let end = (column + 1) * peaks.len() / columns;
        let (min, max) = peaks[start..end]
            .iter()
            .fold((1.0_f32, -1.0_f32), |(min, max), peak| {
                (min.min(peak.min), max.max(peak.max))
            });
        let x = (column as f32 + 0.5) * step;
        let high = mid - max.clamp(-1., 1.) * amplitude;
        let low = mid - min.clamp(-1., 1.) * amplitude;
        top.push(to_point(x, high));
        bottom.push(to_point(x, low.max(high + if sparse { 0. } else { 1. })));
    }
    if columns == 1 {
        result.dot = Some(Bounds::new(
            top[0] - point(px(2.), px(2.)),
            size(px(4.), px(4.)),
        ));
        return result;
    }

    let add_line = |path: &mut PathBuilder, points: &[gpui::Point<Pixels>]| {
        path.move_to(points[0]);
        for &point in &points[1..] {
            path.line_to(point);
        }
    };
    let mut outline = PathBuilder::stroke(px(if sparse { 1.7 } else { 1. }));
    add_line(&mut outline, &top);
    if bottom != top {
        add_line(&mut outline, &bottom);
        let mut envelope = PathBuilder::default();
        add_line(&mut envelope, &top);
        for &point in bottom.iter().rev() {
            envelope.line_to(point);
        }
        envelope.close();
        result.envelope = envelope.build().ok();
    }
    result.outline = outline.build().ok();
    result
}

#[allow(clippy::too_many_arguments)]
fn paint_waveform(
    area: Bounds<Pixels>,
    waveform: &Rc<Waveform>,
    cache: &RefCell<WaveCache>,
    selection: Option<Range<u64>>,
    cursor: u64,
    position: Option<u64>,
    ticks: &[Tick],
    lane_index: usize,
    color_key: usize,
    window: &mut Window,
) {
    let width = f32::from(area.size.width);
    let height = f32::from(area.size.height);
    let lanes = usize::from(lane_index < waveform.peaks.len());
    if width <= 0.0 || height <= 0.0 || lanes == 0 {
        return;
    }
    let view = &waveform.range;
    let x = |frame: u64| {
        (frame.clamp(view.start, view.end) - view.start) as f32 * width
            / (view.end - view.start).max(1) as f32
    };
    let band = selection
        .map(|range| x(range.start)..x(range.end))
        .filter(|range| !range.is_empty());
    let draw = |window: &mut Window, x: f32, y: f32, w: f32, h: f32, color| {
        window.paint_quad(fill(
            Bounds::new(area.origin + point(px(x), px(y)), size(px(w), px(h))),
            color,
        ));
    };
    let lane_height = height / lanes as f32;
    let mask = window.content_mask().bounds;
    let first =
        ((f32::from(mask.origin.y - area.origin.y) / lane_height).floor() as usize).min(lanes);
    let last =
        ((f32::from(mask.bottom() - area.origin.y) / lane_height).ceil() as usize).min(lanes);
    let mut cache = cache.borrow_mut();
    if !cache.waveform.ptr_eq(&Rc::downgrade(waveform)) || area != cache.area {
        cache.waveform = Rc::downgrade(waveform);
        cache.area = area;
        cache.lanes.clear();
        cache.lanes.resize_with(lanes, || None);
    }
    for (channel, lane_cache) in cache.lanes.iter_mut().enumerate().take(last).skip(first) {
        let top = channel as f32 * lane_height;
        let mid = top + lane_height * 0.5;
        let color = lane_color(color_key);
        draw(
            window,
            0.,
            top,
            width,
            lane_height,
            rgb(if channel % 2 == 0 { 0x111111 } else { 0x151515 }).into(),
        );
        if let Some(band) = &band {
            draw(
                window,
                band.start,
                top,
                band.end - band.start,
                lane_height,
                rgb(0x2d3034).into(),
            );
        }
        for tick in ticks {
            draw(
                window,
                (tick.fraction * width).floor(),
                top,
                1.,
                lane_height,
                rgb(if tick.label.is_some() {
                    0x333333
                } else {
                    0x252525
                })
                .into(),
            );
        }
        draw(window, 0., mid.floor(), width, 1., color.opacity(0.27));
        draw(
            window,
            0.,
            (top + lane_height - 1.).max(0.),
            width,
            1.,
            rgb(BORDER).into(),
        );
        let paths = lane_cache.get_or_insert_with(|| {
            lane_paths(area, &waveform.peaks[lane_index], mid, lane_height * 0.40)
        });
        if let Some(path) = &paths.envelope {
            window.paint_path(
                path.clone(),
                linear_gradient(
                    90.,
                    linear_color_stop(color.opacity(0.62), 0.),
                    linear_color_stop(color.opacity(0.32), 1.),
                ),
            );
        }
        if let Some(path) = &paths.outline {
            window.paint_path(path.clone(), color);
        }
        if let Some(dot) = paths.dot {
            window.paint_quad(fill(dot, color));
        }
    }
    if let Some(band) = band {
        for edge in [band.start, band.end] {
            draw(
                window,
                edge.min((width - 1.).max(0.)),
                0.,
                1.,
                height,
                rgb(0xb8b8b8).into(),
            );
        }
        draw(
            window,
            band.start,
            0.,
            band.end - band.start,
            2.,
            rgb(0xd2d2d2).into(),
        );
    } else if view.contains(&cursor) || cursor == view.end && !view.is_empty() {
        draw(
            window,
            x(cursor).min((width - 1.).max(0.)),
            0.,
            1.,
            height,
            rgb(0x929292).into(),
        );
    }
    if let Some(frame) = position.filter(|frame| *frame >= view.start && *frame <= view.end) {
        let playhead = x(frame).min((width - 2.).max(0.));
        draw(
            window,
            (playhead - 1.).max(0.),
            0.,
            4.,
            height,
            rgb(WELL).into(),
        );
        draw(window, playhead, 0., 2., height, rgb(INK).into());
        draw(window, (playhead - 3.).max(0.), 0., 8., 4., rgb(INK).into());
    }
}

#[cfg(test)]
mod tests {
    use super::{format_timecode, ruler_ticks, timecode};

    #[test]
    fn labels_ruler_at_aligned_seconds_and_switches_to_frames_when_zoomed() {
        let ticks = ruler_ticks(&(36_000..528_000), 48_000, false);
        assert!(
            ticks
                .iter()
                .any(|tick| tick.label.as_deref() == Some("00:02.000"))
        );
        assert!(
            ticks
                .windows(2)
                .all(|pair| pair[0].fraction < pair[1].fraction)
        );
        let ticks = ruler_ticks(&(48_001..48_005), 48_000, true);
        let labels: Vec<_> = ticks
            .iter()
            .filter_map(|tick| tick.label.as_deref())
            .collect();
        assert_eq!(labels, ["48001 fr", "48002 fr", "48003 fr", "48004 fr"]);
        assert!(ruler_ticks(&(0..0), 48_000, true).is_empty());
    }

    #[test]
    fn formats_timeline_from_exact_frames() {
        assert_eq!(timecode(0, 48_000), "00:00.000");
        assert_eq!(timecode(47_999, 48_000), "00:00.999");
        assert_eq!(timecode(48_000, 48_000), "00:01.000");
        assert_eq!(timecode(3_142_080, 48_000), "01:05.460");
        assert_eq!(format_timecode(48_001, 48_000, true), "00:01.000020");
    }
}
