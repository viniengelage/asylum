use crate::{CommonAnimationExt, prelude::*};
use gpui::{BoxShadow, Hsla, Pixels, hsla, px};

/// The violet the agent's face and everything it touches are drawn in. It is fixed rather than a
/// theme color because the agent keeps the same face in every theme.
pub fn agent_violet() -> Hsla {
    hsla(268. / 360., 0.86, 0.66, 1.)
}

fn agent_violet_light() -> Hsla {
    hsla(280. / 360., 0.9, 0.78, 1.)
}

/// The board sizes of [`AgentMark`]: lists and tabs, messages and cards, the thread's header and
/// the agent's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentMarkSize {
    Tab,
    Message,
    Header,
    Page,
}

impl AgentMarkSize {
    pub fn pixels(self) -> Pixels {
        match self {
            Self::Tab => px(16.),
            Self::Message => px(24.),
            Self::Header => px(40.),
            Self::Page => px(72.),
        }
    }
}

/// What the ring around an [`AgentMark`] says the agent is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentMarkState {
    #[default]
    Ready,
    Thinking,
    WaitingForYou,
    UsingDock,
}

/// The agent's face: a violet squircle with two eyes, with a ring for what it is doing and, while
/// it operates a dock, a badge with the dock's icon.
#[derive(IntoElement)]
pub struct AgentMark {
    id: ElementId,
    size: AgentMarkSize,
    state: AgentMarkState,
    badge: Option<Icon>,
}

impl AgentMark {
    pub fn new(id: impl Into<ElementId>, size: AgentMarkSize) -> Self {
        Self {
            id: id.into(),
            size,
            state: AgentMarkState::Ready,
            badge: None,
        }
    }

    pub fn state(mut self, state: AgentMarkState) -> Self {
        self.state = state;
        self
    }

    /// The dock's icon, shown while the state is [`AgentMarkState::UsingDock`].
    pub fn badge(mut self, badge: Option<Icon>) -> Self {
        self.badge = badge;
        self
    }
}

impl RenderOnce for AgentMark {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = self.size.pixels();
        let size_value = f32::from(size);
        let eye_width = px((size_value * 0.11).max(2.));
        let eye_height = px((size_value * 0.24).max(4.));
        let eye_color = hsla(250. / 360., 0.3, 0.08, 1.);
        let ring_gap = px((size_value * 0.1).max(2.));
        let outer = size + ring_gap * 2.;
        let shows_ring = self.size != AgentMarkSize::Tab;

        let face = h_flex()
            .flex_none()
            .size(size)
            .justify_center()
            .gap(px((size_value * 0.14).max(2.)))
            .rounded(px(size_value * 0.3))
            .bg(gpui::linear_gradient(
                135.,
                gpui::linear_color_stop(agent_violet(), 0.),
                gpui::linear_color_stop(agent_violet_light(), 1.),
            ))
            .shadow(vec![
                BoxShadow::new(px(0.), px(0.), agent_violet().opacity(0.35))
                    .blur_radius(px(size_value * 0.4)),
            ])
            .child(
                div()
                    .w(eye_width)
                    .h(eye_height)
                    .rounded_full()
                    .bg(eye_color),
            )
            .child(
                div()
                    .w(eye_width)
                    .h(eye_height)
                    .rounded_full()
                    .bg(eye_color),
            );

        let ring_color = match self.state {
            AgentMarkState::WaitingForYou => Some(Color::Warning.color(cx)),
            _ => None,
        };
        let spins = matches!(
            self.state,
            AgentMarkState::Thinking | AgentMarkState::UsingDock
        );
        let badge = (self.state == AgentMarkState::UsingDock)
            .then_some(self.badge)
            .flatten();
        let badge_size = px((size_value * 0.45).max(10.));

        div()
            .id(self.id)
            .flex_none()
            .relative()
            .size(if shows_ring { outer } else { size })
            .flex()
            .items_center()
            .justify_center()
            .child(face)
            .when(shows_ring, |this| {
                this.when_some(ring_color, |this, ring_color| {
                    this.child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded_full()
                            .border_2()
                            .border_color(ring_color),
                    )
                })
                .when(spins, |this| {
                    this.child(
                        div().absolute().inset_0().child(
                            Icon::new(IconName::LoadCircle)
                                .size(IconSize::Custom(rems_from_px(size_value + 4.)))
                                .color(Color::Custom(agent_violet_light()))
                                .with_rotate_animation(2),
                        ),
                    )
                })
            })
            .when_some(badge, |this, badge| {
                this.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .right_0()
                        .size(badge_size)
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .bg(cx.theme().colors().editor_background)
                        .border_1()
                        .border_color(cx.theme().colors().border_variant)
                        .child(
                            badge.size(IconSize::Custom(rems_from_px(f32::from(badge_size) * 0.7))),
                        ),
                )
            })
    }
}

type BannerHandler = Box<dyn Fn(&mut Window, &mut App) + 'static>;

/// The violet band at the top of a dock the agent is using: its face, what it is doing, and
/// buttons to stop it or see it in the thread. Amber while it waits for the user.
#[derive(IntoElement)]
pub struct AgentActivityBanner {
    id: ElementId,
    title: SharedString,
    detail: Option<SharedString>,
    waiting: bool,
    stop_label: SharedString,
    show_thread_label: SharedString,
    on_stop: Option<BannerHandler>,
    on_show_thread: Option<BannerHandler>,
}

impl AgentActivityBanner {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            title: SharedString::default(),
            detail: None,
            waiting: false,
            stop_label: SharedString::default(),
            show_thread_label: SharedString::default(),
            on_stop: None,
            on_show_thread: None,
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = title.into();
        self
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        let detail = detail.into();
        self.detail = (!detail.is_empty()).then_some(detail);
        self
    }

    pub fn waiting(mut self, waiting: bool) -> Self {
        self.waiting = waiting;
        self
    }

    pub fn stop_label(mut self, label: impl Into<SharedString>) -> Self {
        self.stop_label = label.into();
        self
    }

    pub fn show_thread_label(mut self, label: impl Into<SharedString>) -> Self {
        self.show_thread_label = label.into();
        self
    }

    pub fn on_stop(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_stop = Some(Box::new(handler));
        self
    }

    pub fn on_show_thread(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_show_thread = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for AgentActivityBanner {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();
        let tint = if self.waiting {
            Color::Warning.color(cx)
        } else {
            agent_violet()
        };
        let state = if self.waiting {
            AgentMarkState::WaitingForYou
        } else {
            AgentMarkState::Ready
        };
        let stop_id = ElementId::from((self.id.clone(), "stop"));
        let show_id = ElementId::from((self.id.clone(), "show-thread"));
        let mark_id = ElementId::from((self.id.clone(), "mark"));
        h_flex()
            .id(self.id)
            .flex_none()
            .m_2()
            .px_3()
            .py_2()
            .gap_3()
            .rounded(px(10.))
            .border_1()
            .border_color(tint.opacity(0.45))
            .bg(tint.opacity(0.12))
            .child(AgentMark::new(mark_id, AgentMarkSize::Message).state(state))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        Label::new(self.title)
                            .size(LabelSize::Small)
                            .weight(gpui::FontWeight::SEMIBOLD)
                            .truncate(),
                    )
                    .when_some(self.detail, |this, detail| {
                        this.child(
                            Label::new(detail)
                                .size(LabelSize::XSmall)
                                .color(Color::Custom(tint))
                                .truncate(),
                        )
                    }),
            )
            .when_some(self.on_stop, |this, on_stop| {
                this.child(
                    h_flex()
                        .id(stop_id)
                        .flex_none()
                        .h(px(26.))
                        .px_2()
                        .rounded(px(7.))
                        .cursor_pointer()
                        .hover(|this| this.bg(colors.element_hover))
                        .child(Label::new(self.stop_label).size(LabelSize::Small))
                        .on_click(move |_, window, cx| on_stop(window, cx)),
                )
            })
            .when_some(self.on_show_thread, |this, on_show_thread| {
                this.child(
                    h_flex()
                        .id(show_id)
                        .flex_none()
                        .h(px(26.))
                        .px_2()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(colors.border_variant)
                        .bg(colors.element_background)
                        .cursor_pointer()
                        .hover(|this| this.bg(colors.element_hover))
                        .child(Label::new(self.show_thread_label).size(LabelSize::Small))
                        .on_click(move |_, window, cx| on_show_thread(window, cx)),
                )
            })
    }
}
