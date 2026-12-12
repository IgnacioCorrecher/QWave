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
#[path = "skill_setup.rs"]
mod skill_setup;
pub(super) use skill_setup::SkillSetup;
#[path = "tour.rs"]
mod tour;
use icons::Icon;
pub(super) use tour::TourStep;

use super::{
    Change, Copy, Cut, DeleteSelection, Editor, Paste, Quit, Redo, SelectAll, SelectAllLanes,
    SilenceSelection, TogglePlayback, Track, TrimSelection, Undo, Waveform,
};

const ACCENT: u32 = 0x75edc4;
const BACKGROUND: u32 = 0x0e1014;
const TRAY_HEADER: f32 = 24.;
pub(super) fn row_height(minimized: bool) -> f32 {
    if minimized { 42. } else { 142. }
}
const PANEL: u32 = 0x191d23;
const WELL: u32 = 0x101318;
const CONTROL: u32 = 0x252b33;
const BORDER: u32 = 0x2a3039;
const CONTROL_EDGE: u32 = 0x48515d;
const INK: u32 = 0xf2f5f8;
const MUTED: u32 = 0xb1bac7;
const SECONDARY: u32 = 0x818e9e;

fn gutter(compact: bool) -> Pixels {
    px(if compact { 150. } else { 206. })
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = window.viewport_size().width < px(790.);
        let root = div()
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
            .on_action(cx.listener(|editor, _: &Quit, window, cx| editor.close(window, cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(INK))
            .text_size(px(13.))
            .on_action(
                cx.listener(|editor, _: &super::InstallAgentSkill, window, cx| {
                    editor.open_skill_setup(window, cx)
                }),
            )
            .on_action(cx.listener(|editor, _: &super::ShowTour, window, cx| {
                if !editor.is_busy() && editor.skill_setup.is_none() {
                    editor.stop();
                    editor.drag_anchor = None;
                    editor.tour = Some(TourStep::Import);
                    editor.focus.focus(window, cx);
                    cx.notify();
                }
            }));
        if let Some(setup) = &self.skill_setup {
            return root
                .on_key_down(cx.listener(Self::skill_key))
                .on_action(cx.listener(|editor, _: &super::CloseWindow, window, cx| {
                    editor.close(window, cx)
                }))
                .child(self.titlebar(self.track.as_ref(), compact, window.is_fullscreen(), cx))
                .child(setup.page(window.viewport_size().height < px(485.), cx));
        }
        // Keep editor actions, drop targets and timeline gestures out of the tour.
        if let Some(step) = self.tour {
            return root
                .on_key_down(cx.listener(Self::tour_key))
                .on_action(cx.listener(|editor, _: &super::CloseWindow, window, cx| {
                    editor.close(window, cx)
                }))
                .child(self.titlebar(self.track.as_ref(), compact, window.is_fullscreen(), cx))
                .child(self.tour_page(step, cx));
        }
        let zoomed = self
            .track
            .as_ref()
            .is_some_and(|t| t.visible.range != (0..t.audio.info().frames));
        // Reserve the title, toolbar, ruler, transport and optional overview.
        let available =
            f32::from(window.viewport_size().height) - 204. - if zoomed { 32. } else { 0. };
        let tray = if self.minimized.indices.is_empty() {
            0.
        } else {
            (TRAY_HEADER + self.minimized.indices.len() as f32 * row_height(true))
                .min(available * 0.45)
        };
        let height = ((available - tray) / self.expanded.indices.len().max(1) as f32)
            .floor()
            .clamp(120., 360.);
        if height != self.lane_height {
            self.lane_height = height;
            self.expanded.state.remeasure();
        }
        let track = self.track.as_ref();
        self.file_actions(root, cx)
            .on_drop(
                cx.listener(|editor, paths: &gpui::ExternalPaths, window, cx| {
                    if editor.is_busy() {
                        return;
                    }
                    let paths = paths.paths();
                    if let [path] = paths
                        && (editor.project.is_none()
                            || path
                                .extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("qwave")))
                    {
                        let path = path.clone();
                        editor.confirm_discard(window, cx, move |editor, _, cx| {
                            editor.open(path, cx)
                        });
                    } else {
                        editor.import_paths(paths.to_vec(), cx);
                    }
                }),
            )
            .on_action(
                cx.listener(|editor, _: &super::ExportSelection, _, cx| editor.export(true, cx)),
            )
            .on_action(cx.listener(|editor, _: &super::Rewind, _, cx| editor.navigate(true, cx)))
            .on_action(
                cx.listener(|editor, _: &super::ClearSelection, _, cx| editor.navigate(false, cx)),
            )
            .on_action(
                cx.listener(|editor, _: &super::FocusSelection, _, cx| editor.focus_selection(cx)),
            )
            .on_action(cx.listener(|editor, _: &super::FitTimeline, _, cx| {
                if let Some(track) = &editor.track {
                    editor.view(0..track.audio.info().frames, cx)
                }
            }))
            .on_action(cx.listener(|editor, _: &super::FadeIn, _, cx| {
                editor.change(Change::Effect("fade-in"), cx)
            }))
            .on_action(cx.listener(|editor, _: &super::FadeOut, _, cx| {
                editor.change(Change::Effect("fade-out"), cx)
            }))
            .on_action(cx.listener(|editor, _: &super::Normalize, _, cx| {
                editor.change(Change::Effect("normalize"), cx)
            }))
            .on_action(cx.listener(|editor, _: &super::GainDown, _, cx| {
                editor.change(Change::Effect("gain-down"), cx)
            }))
            .on_action(cx.listener(|editor, _: &super::GainUp, _, cx| {
                editor.change(Change::Effect("gain-up"), cx)
            }))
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
            .on_action(cx.listener(|editor, _: &super::ToggleLoop, _, cx| editor.toggle_loop(cx)))
            .on_action(cx.listener(|editor, _: &TogglePlayback, _, cx| editor.toggle_playback(cx)))
            .child(self.titlebar(track, compact, window.is_fullscreen(), cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(self.workspace(track, compact, cx))
                    .when(track.is_some(), |el| {
                        el.child(self.transport(track, compact, cx))
                    })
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
            _ if self.skill_setup.is_some() => "Agent skill".into(),
            Some(track) if self.is_modified() => format!("{}  •", track.name),
            Some(track) => track.name.clone(),
            None if self.project.is_some() => {
                if self.is_modified() {
                    "Untitled  •".into()
                } else {
                    "Untitled".into()
                }
            }
            None => "Audio editor".into(),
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
                    .w(px(if fullscreen { 10. } else { 82. }))
                    // AppKit owns the traffic lights at the left of the titlebar.
                    .when(!fullscreen, |el| el.pl(px(80.)))
                    .child(drag_region().flex_1()),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .pr_3()
                    .gap_1()
                    .child(
                        drag_region()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .px_3()
                            .gap_2()
                            .child(signal(&[5., 10., 15., 9., 5.], 2., 1., ACCENT))
                            .child(div().font_weight(FontWeight::BOLD).child("QWave"))
                            .child(label("/"))
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name),
                            ),
                    )
                    .when(
                        self.project.is_some() && self.tour.is_none() && self.skill_setup.is_none(),
                        |el| {
                            el.child(
                                button("import", Icon::Import, !self.is_busy(), false)
                                    .on_click(cx.listener(|e, _, _, cx| e.import_audio(cx))),
                            )
                            .child(
                                button("save", Icon::Save, !self.is_busy(), false)
                                    .on_click(cx.listener(|e, _, _, cx| e.save_project(cx))),
                            )
                        },
                    )
                    .when_some(
                        track.filter(|_| self.tour.is_none() && self.skill_setup.is_none()),
                        |el, t| {
                            let ready = !self.is_busy() && t.audio.info().frames > 0;
                            el.when(t.selection.is_some(), |el| {
                                el.child(
                                    pill(
                                        "excerpt",
                                        if compact {
                                            "Selection…"
                                        } else {
                                            "Export selection"
                                        },
                                        ready,
                                        false,
                                    )
                                    .on_click(cx.listener(|e, _, _, cx| e.export(true, cx))),
                                )
                            })
                            .child(
                                pill("export", "Export mix", ready, true)
                                    .on_click(cx.listener(|e, _, _, cx| e.export(false, cx))),
                            )
                        },
                    ),
            )
    }

    fn edit_bar(&self, track: &Track, compact: bool, cx: &mut Context<Self>) -> Div {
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
                    (
                        "fade-in",
                        Icon::FadeIn,
                        Change::Effect("fade-in"),
                        selection,
                    ),
                    (
                        "fade-out",
                        Icon::FadeOut,
                        Change::Effect("fade-out"),
                        selection,
                    ),
                    (
                        "normalize",
                        Icon::Normalize,
                        Change::Effect("normalize"),
                        selection,
                    ),
                ]
                .into_iter()
                .map(|(id, name, change, enabled)| {
                    button(id, name, enabled, false).on_click(
                        cx.listener(move |editor, _: &ClickEvent, _, cx| editor.change(change, cx)),
                    )
                }),
            )
            .child(div().flex_1())
            .when(!compact, |el| {
                el.child(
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
            })
            .child(self.zoom_controls(track, compact, cx))
    }

    fn begin_selection(&mut self, x: Pixels, extend: bool, cx: &mut Context<Self>) {
        let Some(track) = &self.track else {
            return;
        };
        let Some(frame) = self.frame_at(x) else {
            return;
        };
        let range = &track.visible.range;
        let width = f32::from(self.chart_bounds.get().size.width).max(1.);
        let tolerance = ((range.end - range.start) as f64 * 5. / f64::from(width)) as u64;
        let mut anchor = if extend { track.cursor } else { frame };
        if let Some(s) = &track.selection {
            let left = frame.abs_diff(s.start);
            let right = frame.abs_diff(s.end);
            if extend || left.min(right) <= tolerance {
                anchor = if left < right { s.end } else { s.start };
            }
        }
        self.drag_anchor = Some(anchor);
        self.select_to(x, cx);
    }

    fn focus_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(range) = self.track.as_ref().and_then(|t| t.selection.clone()) {
            self.view(range, cx);
        }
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
                    .child(self.edit_bar(track, compact, cx))
                    .child(time_ruler(track, compact, self.selected_count(), cx))
                    .child(self.chart(compact, cx))
                    .when(
                        track.visible.range != (0..track.audio.info().frames),
                        |el| el.child(self.overview(track, compact, cx)),
                    ),
                None => el.child(self.placeholder(cx)),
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
            .when(!compact, |el| el.child(label("Zoom")))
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
                        button(
                            "focus-selection",
                            Icon::Focus,
                            !self.is_busy() && track.selection.is_some(),
                            false,
                        )
                        .on_click(cx.listener(|e, _, _, cx| e.focus_selection(cx))),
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

    fn placeholder(&self, cx: &mut Context<Self>) -> Div {
        let empty = self.project.is_some();
        let ready = !self.is_busy();
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .bg(rgb(WELL))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .children((-38i32..=38).map(|i| {
                        let x = i as f32;
                        let height = 3.
                            + (1. - (x / 39.).abs()).powi(2)
                                * (16. + 64. * (x * 1.72 + 0.9).sin().abs());
                        div()
                            .w(px(3.))
                            .h(px(height))
                            .rounded_full()
                            .bg(rgb(ACCENT).opacity(1. - (x / 40.).abs()))
                    })),
            )
            .child(
                div()
                    .mt_2()
                    .text_size(px(23.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if self.loading {
                        "Preparing audio…"
                    } else if empty {
                        "Add audio to your project"
                    } else {
                        "Drop audio here"
                    }),
            )
            .child(div().text_color(rgb(MUTED)).child(if self.loading {
                "Building waveforms"
            } else if empty {
                "Drop files to add them as separate lanes."
            } else {
                "Open a recording or a saved QWave project."
            }))
            .when(!self.loading, |el| {
                el.child(
                    div()
                        .flex()
                        .gap_2()
                        .mt_3()
                        .child(
                            pill(
                                "open",
                                if empty {
                                    "Import audio   ⌘I"
                                } else {
                                    "Open file   ⌘O"
                                },
                                ready,
                                true,
                            )
                            .h(px(36.))
                            .on_click(cx.listener(
                                move |editor, _, window, cx| {
                                    if empty {
                                        editor.import_audio(cx)
                                    } else {
                                        editor.choose_file(window, cx)
                                    }
                                },
                            )),
                        )
                        .child(
                            pill(
                                "new",
                                if empty {
                                    "Add empty lane"
                                } else {
                                    "New project   ⌘N"
                                },
                                ready,
                                false,
                            )
                            .h(px(36.))
                            .on_click(cx.listener(
                                move |editor, _, window, cx| {
                                    if empty {
                                        editor.add_lane(cx)
                                    } else {
                                        editor.new_project(window, cx)
                                    }
                                },
                            )),
                        ),
                )
            })
    }

    fn overview(&self, track: &Track, compact: bool, cx: &mut Context<Self>) -> Div {
        let peaks = Rc::clone(&track.overview);
        let total = track.audio.info().frames as f32;
        let range = track.visible.range.clone();
        let cursor = self.position.unwrap_or(track.cursor);
        div()
            .flex_none()
            .h(px(32.))
            .flex()
            .items_center()
            .border_t_1()
            .border_color(rgb(BORDER))
            .child(div().w(gutter(compact)).pl_3().child(label("Overview")))
            .child(
                div()
                    .flex_1()
                    .relative()
                    .h_full()
                    .overflow_hidden()
                    .cursor_crosshair()
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |area, _, window, _| {
                                let width = f32::from(area.size.width);
                                let height = f32::from(area.size.height);
                                let x = |frame: u64| width * frame as f32 / total;
                                let mut bar = |left: f32, w: f32, h: f32, color: gpui::Hsla| {
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            area.origin + point(px(left), px((height - h) / 2.)),
                                            size(px(w), px(h)),
                                        ),
                                        color,
                                    ));
                                };
                                let step = width / peaks.len().max(1) as f32;
                                for (i, p) in peaks.iter().enumerate() {
                                    bar(
                                        i as f32 * step,
                                        step.max(1.),
                                        (p.min.abs().max(p.max.abs()).min(1.) * 23.).max(1.),
                                        rgb(SECONDARY).into(),
                                    );
                                }
                                bar(
                                    x(range.start),
                                    (x(range.end) - x(range.start)).max(2.),
                                    height,
                                    rgb(ACCENT).opacity(0.25).into(),
                                );
                                for edge in [range.start, range.end] {
                                    bar(x(edge).min(width - 1.), 1., height, rgb(ACCENT).into());
                                }
                                bar(x(cursor), 1., height, rgb(INK).into());
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|editor, event: &MouseDownEvent, _, cx| {
                            if let Some(track) = &editor.track {
                                let frames = track.audio.info().frames;
                                let center = (editor.chart_fraction(event.position.x)
                                    * frames as f64)
                                    .round() as u64;
                                let span = track.requested.end - track.requested.start;
                                let start = center.saturating_sub(span / 2).min(frames - span);
                                editor.view(start..start + span, cx);
                            }
                        }),
                    ),
            )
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
                                .child(label("Restore to adjust mix")),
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
        let height = if collapsed {
            row_height(true)
        } else {
            self.lane_height
        };
        let bounds = Rc::clone(&self.chart_bounds);
        let waveform = Rc::clone(&track.visible);
        let cache = self.wave_cache.borrow_mut().entry(id).or_default().clone();
        let timing = Rc::clone(&self.timing);
        let timing_rows = Rc::clone(&self.timing_rows);
        let timing_ready = !self.loading;
        let selection = track.selection.clone().filter(|_| selected);
        let audible = !lane.muted && (lane.solo || !project.tracks().iter().any(|l| l.solo));
        let cursor = track.cursor;
        let position = self.position;
        let ticks = ruler_ticks(&waveform.range, track.audio.info().sample_rate, compact);
        let stereo = project.is_stereo_start(index);
        let name = if stereo {
            lane.name
                .strip_suffix(" 1")
                .unwrap_or(&lane.name)
                .to_owned()
        } else {
            lane.name.clone()
        };
        let route = if stereo {
            "Stereo".to_string()
        } else if lane.is_centered() {
            "Mono".to_string()
        } else if project.output_channels() == 2 {
            if lane.output_channel == 0 {
                "Left".into()
            } else {
                "Right".into()
            }
        } else {
            format!("Out {}", lane.output_channel + 1)
        };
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
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            )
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
        let control = |action: &'static str, icon: Icon, on: bool, tint: u32| {
            let (name, _, svg) = icon.details();
            div()
                .id((action, id))
                .role(gpui::Role::Button)
                .aria_label(name)
                .flex()
                .items_center()
                .justify_center()
                .w(px(30.))
                .h(px(23.))
                .rounded_md()
                .bg(rgb(if on { tint } else { CONTROL }))
                .text_color(rgb(if on { BACKGROUND } else { MUTED }))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(11.))
                .child(gpui::svg().data(svg).size(px(15.)).text_color(rgb(if on {
                    BACKGROUND
                } else {
                    MUTED
                })))
                .when(ready, |el| {
                    el.cursor_pointer()
                        .hover(|s| s.border_1().border_color(rgb(MUTED)))
                        .on_click(cx.listener(move |editor, _, window, cx| {
                            editor.focus.focus(window, cx);
                            editor.lane_action(id, action, false, cx)
                        }))
                })
        };
        let header = div()
            .w(gutter(compact))
            .flex_none()
            .flex()
            .flex_col()
            .justify_center()
            .gap_2()
            .px_2()
            .border_l_2()
            .border_color(if selected {
                lane_color(id as usize)
            } else {
                rgb(BORDER).into()
            })
            .bg(rgb(if selected { 0x202830 } else { PANEL }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(select.flex_1())
                    .when(collapsed && lane.muted, |el| {
                        el.child(label("M").text_color(rgb(0xff9b8a)))
                    })
                    .when(collapsed && lane.solo, |el| {
                        el.child(label("S").text_color(rgb(0xffd079)))
                    })
                    .child(toggle)
                    .child(remove),
            )
            .when(!collapsed, |el| {
                el.child(mono().text_color(rgb(MUTED)).child(format!(
                    "{}  ·  {}",
                    route,
                    timecode(lane.audio.info().frames, project.sample_rate())
                )))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(control("mute", Icon::SpeakerMuted, lane.muted, 0xff9b8a))
                        .child(control("solo", Icon::SoloSquare, lane.solo, 0xffd079))
                        .when(stereo, |row| {
                            row.child(button(("split", id), Icon::Split, ready, false).on_click(
                                cx.listener(move |editor, _: &ClickEvent, window, cx| {
                                    editor.focus.focus(window, cx);
                                    editor.lane_action(id, "split", false, cx)
                                }),
                            ))
                        })
                        .child(div().flex_1())
                        .when(!audible, |el| el.child(label("Muted"))),
                )
            });
        let wave = canvas(
            move |area, _, _| bounds.set(area),
            move |area, (), window, _| {
                paint_waveform(
                    area,
                    &waveform,
                    &cache,
                    selection,
                    cursor,
                    position,
                    &ticks,
                    index..index + if stereo { 2 } else { 1 },
                    id as usize,
                    audible,
                    window,
                );
                // Endpoint: first nonempty lane canvas painted after the input was chosen.
                if timing_ready
                    && area.size.width > px(0.)
                    && area.size.height > px(0.)
                    && waveform
                        .peaks
                        .get(index)
                        .is_some_and(|peaks| !peaks.is_empty())
                    && let Some(start) = timing.take()
                {
                    eprintln!(
                        "QWave timing: first waveform lane draw: {:.1} ms; row builds: {}",
                        start.elapsed().as_secs_f64() * 1000.,
                        timing_rows.get()
                    );
                }
            },
        )
        .absolute()
        .inset_0();
        let chart = div()
            .relative()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .cursor_crosshair()
            .child(wave)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |editor, event: &MouseDownEvent, window, cx| {
                    if editor.is_busy() {
                        return;
                    }
                    editor.focus.focus(window, cx);
                    if !selected {
                        editor.lane_action(id, "select", false, cx);
                    }
                    if event.click_count == 2 {
                        editor.drag_anchor = None;
                        editor.select_all(cx);
                        return;
                    }
                    editor.begin_selection(event.position.x, event.modifiers.shift, cx);
                }),
            )
            .on_mouse_move(cx.listener(|editor, event: &MouseMoveEvent, _, cx| {
                if event.dragging() {
                    editor.select_to(event.position.x, cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(end_selection))
            .on_mouse_up_out(MouseButton::Left, cx.listener(end_selection))
            .on_scroll(cx.listener(|editor, event: &ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(28.));
                let x = if event.modifiers.shift && delta.x == px(0.) {
                    delta.y
                } else {
                    delta.x
                };
                if x != px(0.)
                    && (event.modifiers.shift || delta.x.abs() > delta.y.abs())
                    && editor.pan(x, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .on_pinch(cx.listener(|editor, event: &PinchEvent, _, cx| {
                editor.zoom(
                    (1.0 + f64::from(event.delta)).clamp(0.5, 2.0),
                    editor.chart_fraction(event.position.x),
                    cx,
                );
            }));
        Some(
            div()
                .w_full()
                .flex()
                .flex_none()
                .h(px(height))
                .border_b_1()
                .border_color(rgb(BORDER))
                .child(header)
                .child(chart),
        )
    }

    fn meter(&self, compact: bool) -> Div {
        let Some(track) = &self.track else {
            return div();
        };
        let info = track.audio.info();
        let range = if let Some(pos) = self.position {
            pos.saturating_sub(u64::from(info.sample_rate) / 25)..pos.max(1).min(info.frames)
        } else {
            0..info.frames
        };
        let peak = track
            .audio
            .waveform(range, 1)
            .ok()
            .and_then(|v| v.first().copied())
            .map_or(0., |p| p.max.abs().max(p.min.abs()));
        let db = 20. * peak.log10();
        let color = if peak > 1. {
            0xff8679
        } else if db > -3. {
            0xffce80
        } else {
            ACCENT
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .mr_3()
            .when(!compact, |el| el.child(label("Peak")))
            .child(
                div()
                    .w(px(if compact { 58. } else { 116. }))
                    .h(px(5.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(rgb(CONTROL_EDGE))
                    .child(
                        div()
                            .h_full()
                            .w(relative(((db + 60.) / 60.).clamp(0., 1.)))
                            .bg(rgb(color)),
                    ),
            )
            .child(
                mono()
                    .min_w(px(75.))
                    .text_color(rgb(color))
                    .child(if peak > 0. {
                        format!("{db:+.1} dBFS")
                    } else {
                        "−∞ dBFS".into()
                    }),
            )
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
                    .h(px(62.))
                    .px_3()
                    .bg(rgb(PANEL))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                button("rewind", Icon::Start, playable, false)
                                    .on_click(cx.listener(|e, _, _, cx| e.navigate(true, cx))),
                            )
                            .child(button("play", play_label, playable, true).on_click(
                                cx.listener(|editor, _: &ClickEvent, _, cx| {
                                    editor.toggle_playback(cx)
                                }),
                            ))
                            .child(
                                button("loop", Icon::Loop, true, false)
                                    .on_click(
                                        cx.listener(|editor, _, _, cx| editor.toggle_loop(cx)),
                                    )
                                    .when(
                                        self.repeat.load(std::sync::atomic::Ordering::Relaxed),
                                        |el| {
                                            el.bg(rgb(0x235449))
                                                .border_1()
                                                .border_color(rgb(ACCENT))
                                        },
                                    ),
                            )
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
                            .child(
                                mono()
                                    .text_size(px(17.))
                                    .line_height(px(22.))
                                    .text_color(rgb(ACCENT))
                                    .child(position),
                            )
                            .child(mono().text_color(rgb(SECONDARY)).child("/"))
                            .child(mono().text_size(px(13.)).child(duration)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(self.meter(compact))
                            .when(!compact, |el| {
                                el.child(
                                    div().size(px(6.)).rounded_full().bg(rgb(if self.playing {
                                        ACCENT
                                    } else {
                                        SECONDARY
                                    })),
                                )
                                .child(label(status))
                            }),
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
                            .child(if self.is_busy() {
                                status.to_owned()
                            } else if let Some(notice) = &self.notice {
                                notice.clone()
                            } else if let Some(range) = selection {
                                format!(
                                    "{} selected   ·   {} → {}   ·   {} frames",
                                    timecode(range.end - range.start, sample_rate),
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
                    .when(!compact, |el| {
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

fn pill(id: &'static str, text: &'static str, enabled: bool, primary: bool) -> Stateful<Div> {
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(text)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .h(px(28.))
        .px_3()
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .bg(rgb(if primary { ACCENT } else { CONTROL }))
        .text_color(rgb(if primary { BACKGROUND } else { INK }))
        .when(enabled, |el| {
            el.cursor_pointer()
                .tab_index(0)
                .hover(move |s| s.bg(rgb(if primary { 0xa1ffdd } else { 0x323944 })))
        })
        .when(!enabled, |el| el.opacity(0.45))
        .child(text)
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
        .when(!enabled, |el| el.opacity(0.48))
        .when(enabled && primary, |el| {
            el.cursor_pointer()
                .size(px(38.))
                .rounded_full()
                .bg(rgb(ACCENT))
                .hover(|s| s.bg(rgb(0xa1ffdd)))
        })
        .when(enabled && !primary, |el| {
            el.cursor_pointer()
                .hover(|s| s.bg(rgb(0x323944)))
                .active(|s| s.bg(rgb(CONTROL_EDGE)))
        });
    ActionButton { element, enabled }
}

fn lane_color(channel: usize) -> gpui::Hsla {
    const COLORS: [u32; 12] = [
        0x73ddfc, 0x6fe3c0, 0x84b9ff, 0xa2e993, 0xf9a8d4, 0xf3d573, 0x67e6c6, 0x91aaff, 0xff9595,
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

fn time_ruler(track: &Track, compact: bool, count: usize, cx: &mut Context<Editor>) -> Div {
    let range = &track.visible.range;
    let rate = track.audio.info().sample_rate;
    div()
        .flex()
        .flex_none()
        .h(px(30.))
        .border_b_1()
        .border_color(rgb(BORDER))
        .bg(rgb(0x171b21))
        .child(
            div()
                .w(gutter(compact))
                .flex_none()
                .flex()
                .items_center()
                .pl_3()
                .border_r_1()
                .border_color(rgb(BORDER))
                .child(
                    mono()
                        .text_color(rgb(if count > 0 { ACCENT } else { MUTED }))
                        .child(format!(
                            "{count} {} selected",
                            if count == 1 { "lane" } else { "lanes" }
                        )),
                ),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .overflow_hidden()
                .h_full()
                .cursor_crosshair()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|e, event: &MouseDownEvent, _, cx| {
                        if !e.is_busy() {
                            e.drag_anchor = e.frame_at(event.position.x);
                            e.select_to(event.position.x, cx);
                            e.drag_anchor = None;
                        }
                    }),
                )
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
    channels: Range<usize>,
    color_key: usize,
    audible: bool,
    window: &mut Window,
) {
    let width = f32::from(area.size.width);
    let height = f32::from(area.size.height);
    let lane_index = channels.start;
    let lanes = channels
        .len()
        .min(waveform.peaks.len().saturating_sub(lane_index));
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
    if !cache.waveform.ptr_eq(&Rc::downgrade(waveform))
        || area != cache.area
        || cache.lanes.len() != lanes
    {
        cache.waveform = Rc::downgrade(waveform);
        cache.area = area;
        cache.lanes.clear();
        cache.lanes.resize_with(lanes, || None);
    }
    for (channel, lane_cache) in cache.lanes.iter_mut().enumerate().take(last).skip(first) {
        let top = channel as f32 * lane_height;
        let mid = top + lane_height * 0.5;
        let color = if audible {
            lane_color(color_key)
        } else {
            rgb(0x536070).into()
        };
        draw(
            window,
            0.,
            top,
            width,
            lane_height,
            rgb(if lane_index.is_multiple_of(2) {
                0x13181e
            } else {
                0x12161c
            })
            .into(),
        );
        if let Some(band) = &band {
            draw(
                window,
                band.start,
                top,
                band.end - band.start,
                lane_height,
                rgb(0x21403c).into(),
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
                    0x303942
                } else {
                    0x1d242c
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
            lane_paths(
                area,
                &waveform.peaks[lane_index + channel],
                mid,
                lane_height * 0.45,
            )
        });
        if let Some(path) = &paths.envelope {
            window.paint_path(
                path.clone(),
                linear_gradient(
                    90.,
                    linear_color_stop(color.opacity(0.83), 0.),
                    linear_color_stop(color.opacity(0.47), 1.),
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
            draw(window, (edge - 3.).max(0.), 0., 6., 7., rgb(ACCENT).into());
            draw(
                window,
                edge.min((width - 1.).max(0.)),
                0.,
                1.,
                height,
                rgb(ACCENT).into(),
            );
        }
        draw(
            window,
            band.start,
            0.,
            band.end - band.start,
            2.,
            rgb(ACCENT).into(),
        );
    } else if view.contains(&cursor) || cursor == view.end && !view.is_empty() {
        draw(
            window,
            x(cursor).min((width - 1.).max(0.)),
            0.,
            1.,
            height,
            rgb(0xe0e7f2).into(),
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
