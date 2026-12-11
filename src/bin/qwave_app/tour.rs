use super::*;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum TourStep {
    Import,
    Edit,
    Export,
}

fn marker() -> Option<std::path::PathBuf> {
    Some(std::env::home_dir()?.join("Library/Application Support/QWave/quick-tour-seen"))
}

impl TourStep {
    pub(crate) fn first_launch() -> Option<Self> {
        (!marker().is_some_and(|p| p.is_file())).then_some(Self::Import)
    }

    fn next(self) -> Option<Self> {
        match self {
            Self::Import => Some(Self::Edit),
            Self::Edit => Some(Self::Export),
            Self::Export => None,
        }
    }

    fn back(self) -> Self {
        match self {
            Self::Import | Self::Edit => Self::Import,
            Self::Export => Self::Edit,
        }
    }
}

impl Editor {
    fn go_to(&mut self, step: Option<TourStep>, window: &mut Window, cx: &mut Context<Self>) {
        if step.is_none()
            && let Some(path) = marker()
            && let Err(err) = std::fs::create_dir_all(path.parent().unwrap())
                .and_then(|_| std::fs::write(path, b""))
        {
            eprintln!("qwave: could not save quick tour preference: {err}");
        }
        self.tour = step;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn tour_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(step) = self.tour else { return };
        let key = &event.keystroke;
        if event.is_held || key.modifiers.modified() {
            return;
        }
        let target = match key.key.as_str() {
            "escape" => None,
            "left" => Some(step.back()),
            "right" => step.next(),
            // GPUI activates focused buttons itself on key-up.
            "enter" | "space" if self.focus.is_focused(window) => step.next(),
            _ => return,
        };
        cx.stop_propagation();
        self.go_to(target, window, cx);
    }

    pub(super) fn tour_page(&self, step: TourStep, cx: &mut Context<Self>) -> Div {
        let (number, title, lines) = match step {
            TourStep::Import => (
                1,
                "Start with a recording",
                [
                    "Drop a file into QWave or press ⌘I to import audio.",
                    "Each channel gets its own lane on the timeline.",
                    "Save your project with ⌘S to pick up where you left off.",
                ],
            ),
            TourStep::Edit => (
                2,
                "Choose what to edit",
                [
                    "Click a lane name to target it. Shift-click to add more.",
                    "Drag across a targeted waveform to select time.",
                    "Try Audio → Fade In on that range. Undo with ⌘Z.",
                ],
            ),
            TourStep::Export => (
                3,
                "Listen and export",
                [
                    "Press Space to play the selection. Toggle looping with ⌘L.",
                    "Use Solo or Mute to control what you hear and export.",
                    "Export the selected time with ⌥⌘E or the full mix with ⇧⌘E.",
                ],
            ),
        };
        let button = |id, text, primary, target| {
            pill(id, text, true, primary)
                .h(px(32.))
                .border_1()
                .border_color(rgb(if primary { ACCENT } else { CONTROL }))
                .focus_visible(|s| s.border_color(rgb(INK)))
                .on_click(
                    cx.listener(move |editor, _, window, cx| editor.go_to(target, window, cx)),
                )
        };
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                mono()
                    .text_color(rgb(ACCENT))
                    .child(format!("QUICK TOUR   {number} / 3")),
            )
            .child(div().flex().gap_1().children((1..=3).map(|i| {
                div()
                    .w(px(26.))
                    .h(px(3.))
                    .rounded_full()
                    .bg(rgb(if i <= number { ACCENT } else { CONTROL_EDGE }))
            })));
        let controls = div()
            .mt_1()
            .flex()
            .items_center()
            .gap_2()
            .child(button("skip-tour", "Skip tour", false, None))
            .child(keycap("esc"))
            .child(div().flex_1())
            .when(step != TourStep::Import, |row| {
                row.child(button("tour-back", "←  Back", false, Some(step.back())))
            })
            .child(button(
                "tour-next",
                if step.next().is_some() {
                    "Next  →"
                } else {
                    "Finish"
                },
                true,
                step.next(),
            ));
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(WELL))
            .child(
                div()
                    .w(px(498.))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .bg(rgb(PANEL))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .rounded_xl()
                    .child(header)
                    .child(preview(step))
                    .child(
                        div()
                            .text_size(px(22.))
                            .line_height(px(26.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_color(rgb(MUTED))
                            .line_height(px(21.))
                            .children(lines.map(|line| div().child(line))),
                    )
                    .child(controls),
            )
    }
}

// Show the same recording as separate channels, a targeted range, then a mix.
fn preview(step: TourStep) -> Div {
    let mix = step == TourStep::Export;
    div()
        .h(px(76.))
        .flex()
        .flex_col()
        .justify_center()
        .gap_1()
        .rounded_md()
        .bg(rgb(WELL))
        .children((0..if mix { 1 } else { 2 }).map(|lane| {
            let targeted = step == TourStep::Edit && lane == 0;
            let bars = (0..96).map(|i| {
                let x = i as f32 + lane as f32 * 2.;
                let amplitude = (0.25 + 0.75 * (x * 0.11).sin().abs()) * (x * 1.73).cos().abs();
                let selected = (targeted || mix) && (22..58).contains(&i);
                div()
                    .w(px(4.))
                    .h(px(if mix { 56. } else { 30. }))
                    .flex()
                    .items_center()
                    .when(selected, |el| el.bg(rgb(0x24483f)))
                    .when(mix && i == 44, |el| el.border_l_1().border_color(rgb(INK)))
                    .child(
                        div()
                            .w(px(2.))
                            .rounded_full()
                            .h(px(2. + amplitude * if mix { 46. } else { 24. }))
                            .bg(rgb(if selected {
                                INK
                            } else if lane == 0 {
                                ACCENT
                            } else {
                                0x81b6fa
                            })),
                    )
            });
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap_3()
                .child(
                    mono()
                        .text_color(rgb(if targeted { ACCENT } else { MUTED }))
                        .child(if mix {
                            "MIX"
                        } else if lane == 0 {
                            "L"
                        } else {
                            "R"
                        }),
                )
                .child(div().flex().items_center().children(bars))
        }))
}
