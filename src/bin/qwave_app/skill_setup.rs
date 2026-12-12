use super::*;
use gpui::AnimationExt;
use qwave::skill::{Agent, Installation};
use std::time::Duration;

const PROMPT: &str = "Use QWave to fade in the first second of the attached recording. Save a new WAV, keep the original, and check that the duration is unchanged.";

enum Step {
    Choose,
    Review,
    Installing(usize),
    Failed(String),
    Ready(bool),
}

pub(crate) struct SkillSetup {
    selected: Vec<Agent>,
    step: Step,
}

impl Editor {
    pub(super) fn open_skill_setup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy() || self.skill_setup.is_some() {
            return;
        }
        self.stop();
        self.drag_anchor = None;
        self.skill_setup = Some(SkillSetup {
            selected: Vec::new(),
            step: Step::Choose,
        });
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn skill_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.is_held || event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.skill_action(false, window, cx),
            "enter" if self.focus.is_focused(window) => self.skill_action(true, window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn skill_action(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(setup) = &mut self.skill_setup else {
            return;
        };
        match (&setup.step, next) {
            (Step::Installing(_), _) => return,
            (Step::Choose, true) if setup.selected.is_empty() => return,
            (Step::Choose, true) => setup.step = Step::Review,
            (Step::Review | Step::Failed(_), false) => setup.step = Step::Choose,
            (Step::Review | Step::Failed(_), true) => {
                setup.step = Step::Installing(0);
                let agents = setup.selected.clone();
                let executor = cx.background_executor().clone();
                cx.spawn(async move |editor, cx| {
                    // Keep fast local operations legible without blocking the UI.
                    let mut plan: Option<Installation> = None;
                    for phase in 0..3 {
                        let pause = executor.timer(Duration::from_millis(300));
                        let targets = agents.clone();
                        let result = executor
                            .spawn(async move {
                                match plan {
                                    None => Installation::prepare(&targets).map(Some),
                                    Some(job) if phase == 1 => job.write().map(|_| Some(job)),
                                    Some(job) => job.verify().map(|_| None),
                                }
                            })
                            .await;
                        pause.await;
                        let (step, remaining) = match result {
                            Ok(Some(job)) => (Step::Installing(phase + 1), Some(job)),
                            Ok(None) => (Step::Ready(false), None),
                            Err(err) => (Step::Failed(err.to_string()), None),
                        };
                        if editor
                            .update(cx, |editor, cx| {
                                if let Some(setup) = &mut editor.skill_setup {
                                    setup.step = step;
                                }
                                cx.notify();
                            })
                            .is_err()
                            || remaining.is_none()
                        {
                            break;
                        }
                        plan = remaining;
                    }
                })
                .detach();
            }
            _ => self.skill_setup = None,
        }
        self.focus.focus(window, cx);
        cx.notify();
    }
}

fn logo(agent: Agent, side: f32) -> impl IntoElement {
    // Lobe Icons, MIT (see assets/agents/LICENSE).
    let (data, color): (&'static [u8], _) = match agent {
        Agent::Codex => (include_bytes!("../../../assets/agents/codex.svg"), 0x89bfff),
        Agent::OpenCode => (include_bytes!("../../../assets/agents/opencode.svg"), INK),
        Agent::ClaudeCode => (
            include_bytes!("../../../assets/agents/claude.svg"),
            0xf3936c,
        ),
    };
    gpui::svg().data(data).size(px(side)).text_color(rgb(color))
}

impl SkillSetup {
    pub(crate) fn installing(&self) -> bool {
        matches!(self.step, Step::Installing(_))
    }

    fn card(&self, agent: Agent, cx: &mut Context<Editor>) -> Stateful<Div> {
        let checked = self.selected.contains(&agent);
        div()
            .id(agent.name())
            .role(gpui::Role::CheckBox)
            .aria_label(agent.name())
            .aria_toggled(if checked {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .tab_index(0)
            .cursor_pointer()
            .relative()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .rounded_lg()
            .border_1()
            .border_color(rgb(if checked { ACCENT } else { BORDER }))
            .bg(rgb(if checked { 0x18342f } else { WELL }))
            .hover(|s| s.border_color(rgb(ACCENT)))
            .focus_visible(|s| s.border_color(rgb(INK)))
            .child(
                div()
                    .absolute()
                    .top_2()
                    .right_2()
                    .size(px(16.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(if checked { ACCENT } else { CONTROL_EDGE }))
                    .when(checked, |el| {
                        el.bg(rgb(ACCENT))
                            .text_color(rgb(BACKGROUND))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.))
                            .child("✓")
                    }),
            )
            .child(logo(agent, 34.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(agent.name()))
            .on_click(cx.listener(move |editor, _, _, cx| {
                if let Some(setup) = &mut editor.skill_setup
                    && matches!(setup.step, Step::Choose)
                {
                    if checked {
                        setup.selected.retain(|a| *a != agent);
                    } else {
                        setup.selected.push(agent);
                    }
                    cx.notify();
                }
            }))
    }

    pub(super) fn page(&self, small: bool, cx: &mut Context<Editor>) -> Div {
        let (index, title, hint, back, next) = match self.step {
            Step::Choose => (
                1,
                "Choose your agents",
                "Select one or more agents to edit audio with QWave.",
                "Cancel",
                "Continue  →",
            ),
            Step::Review => (
                2,
                "Review installation",
                "OpenCode can also read skills installed for Codex or Claude Code.",
                "Back",
                "Install skill",
            ),
            Step::Installing(_) => (
                3,
                "Installing the QWave skill",
                "Only the selected skill folders are used.",
                "",
                "",
            ),
            Step::Failed(_) => (
                3,
                "Installation interrupted",
                "Check the destination below, then try again.",
                "Back",
                "Retry",
            ),
            Step::Ready(_) => (
                4,
                "Your skill is ready",
                "Start a new chat, attach a recording and paste this prompt.",
                "",
                "Done",
            ),
        };
        let body = div()
            .flex()
            .h(px(if small { 100. } else { 120. }))
            .rounded_lg();
        let body = match &self.step {
            Step::Choose => body
                .gap_2()
                .children(Agent::ALL.map(|agent| self.card(agent, cx)))
                .into_any_element(),
            Step::Review => body
                .bg(rgb(WELL))
                .px_3()
                .flex_col()
                .justify_center()
                .gap_2()
                .children(self.selected.iter().map(|&agent| {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(logo(agent, 18.))
                        .child(agent.name())
                        .child(div().flex_1())
                        .child(
                            mono()
                                .text_color(rgb(MUTED))
                                .child(format!("~/{}/SKILL.md", agent.directory())),
                        )
                }))
                .into_any_element(),
            Step::Installing(phase) => {
                let phase = *phase;
                let status = [
                    "Checking destinations…",
                    "Writing skill files…",
                    "Verifying installation…",
                ][phase];
                body.flex_col()
                    .justify_center()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .children(self.selected.iter().map(|&a| logo(a, 22.)))
                            .child(div().flex_1())
                            .child(status),
                    )
                    .child(
                        div()
                            .id("skill-progress")
                            .role(gpui::Role::ProgressIndicator)
                            .aria_label(status)
                            .aria_numeric_value(phase as f64)
                            .aria_max_numeric_value(3.)
                            .h(px(6.))
                            .rounded_full()
                            .bg(rgb(CONTROL))
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(rgb(ACCENT))
                                    .with_animation(
                                        ("skill-fill", phase),
                                        gpui::Animation::new(Duration::from_millis(280)),
                                        move |bar, fraction| {
                                            bar.w(relative((phase as f32 + fraction) / 3.))
                                        },
                                    ),
                            ),
                    )
                    .into_any_element()
            }
            Step::Failed(message) => body
                .id("skill-error")
                .overflow_y_scroll()
                .bg(rgb(WELL))
                .p_3()
                .text_color(rgb(0xffaf99))
                .child(message.clone())
                .into_any_element(),
            Step::Ready(_) => body
                .bg(rgb(WELL))
                .p_4()
                .flex_col()
                .justify_center()
                .line_height(px(21.))
                .child(PROMPT)
                .into_any_element(),
        };
        let button = |id, label, primary, enabled| {
            pill(id, label, enabled, primary)
                .h(px(32.))
                .border_1()
                .border_color(rgb(if primary { ACCENT } else { CONTROL }))
                .focus_visible(|s| s.border_color(rgb(INK)))
                .when(enabled, |el| {
                    el.on_click(cx.listener(move |editor, _, window, cx| {
                        editor.skill_action(primary, window, cx)
                    }))
                })
        };
        let footer = div()
            .h(px(32.))
            .flex()
            .items_center()
            .gap_2()
            .when(!back.is_empty(), |el| {
                el.child(button("skill-back", back, false, true))
            })
            .when(
                !self.selected.is_empty() && matches!(self.step, Step::Choose),
                |el| {
                    el.child(
                        div()
                            .text_color(rgb(MUTED))
                            .child(format!("{} selected", self.selected.len())),
                    )
                },
            )
            .when(self.installing(), |el| {
                el.child(
                    mono()
                        .text_color(rgb(MUTED))
                        .child("LOCAL INSTALL   /   SKILL.md"),
                )
            })
            .child(div().flex_1())
            .when_some(
                if let Step::Ready(copied) = self.step {
                    Some(copied)
                } else {
                    None
                },
                |el, copied| {
                    el.child(
                        pill(
                            "copy-prompt",
                            if copied { "Copied ✓" } else { "Copy prompt" },
                            true,
                            false,
                        )
                        .h(px(32.))
                        .border_1()
                        .border_color(rgb(CONTROL))
                        .focus_visible(|s| s.border_color(rgb(INK)))
                        .on_click(cx.listener(|editor, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(PROMPT.into()));
                            if let Some(setup) = &mut editor.skill_setup {
                                setup.step = Step::Ready(true);
                            }
                            cx.notify();
                        })),
                    )
                },
            )
            .when(!next.is_empty(), |el| {
                el.child(button("skill-next", next, true, !self.selected.is_empty()))
            });
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(WELL))
            .child(
                div()
                    .w(px(506.))
                    .flex()
                    .flex_col()
                    .p_5()
                    .gap(px(if small { 10. } else { 18. }))
                    .rounded_xl()
                    .border_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(PANEL))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                mono()
                                    .text_color(rgb(ACCENT))
                                    .child(format!("AGENT SKILL   {index} / 4")),
                            )
                            .child(div().flex().gap_1().children((1..=4).map(|i| {
                                div()
                                    .w(px(26.))
                                    .h(px(3.))
                                    .rounded_full()
                                    .bg(rgb(if i <= index { ACCENT } else { CONTROL_EDGE }))
                            }))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(23.))
                                    .line_height(px(28.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(div().text_color(rgb(MUTED)).child(hint)),
                    )
                    .child(body)
                    .child(footer),
            )
    }
}
