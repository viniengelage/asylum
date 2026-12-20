use super::{ThreadView, ToolCallLayout};
use acp_thread::{ToolCall, ToolCallStatus};
use agent_client_protocol::v2::schema as acp_v2;
use gpui::{Div, FocusHandle, FontWeight, px};
use i18n::t;
use task_agents::ToolAccess;
use ui::{StatusTone, prelude::*, status_pill};

const MAX_PREVIEW_LINES: usize = 12;

/// What a dock tool call will run, as the card previews it: the SQL or ES|QL, the request with
/// its body, or the container action.
fn preview_text(raw_input: &serde_json::Value) -> Option<String> {
    let field = |name: &str| {
        raw_input
            .get(name)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
    };
    if let Some(code) = field("sql").or_else(|| field("query")) {
        return Some(code.to_owned());
    }
    if let Some(operation) = field("operation") {
        let mut text = operation.to_owned();
        if let Some(body) = raw_input.get("body").filter(|body| !body.is_null()) {
            let body = match body {
                serde_json::Value::String(text) => text.clone(),
                body => serde_json::to_string_pretty(body).unwrap_or_default(),
            };
            text.push('\n');
            text.push_str(&body);
        }
        return Some(text);
    }
    field("command").map(str::to_owned)
}

fn shorten_preview(text: &str) -> String {
    let mut lines = text.lines();
    let mut shown = lines
        .by_ref()
        .take(MAX_PREVIEW_LINES)
        .collect::<Vec<_>>()
        .join("\n");
    if lines.next().is_some() {
        shown.push_str("\n…");
    }
    shown
}

impl ThreadView {
    /// The card a dock's tool asks for confirmation with: the dock's icon, what will happen in a
    /// sentence, the risk in a pill, a preview of what runs and the permission buttons. `None`
    /// for tools that aren't a dock's, which keep the generic card.
    pub(super) fn render_dock_permission_card(
        &self,
        active_session_id: &acp_v2::SessionId,
        entry_ix: usize,
        tool_call: &ToolCall,
        focus_handle: &FocusHandle,
        layout: ToolCallLayout,
        cx: &Context<Self>,
    ) -> Option<Div> {
        if !matches!(tool_call.status(), ToolCallStatus::WaitingForConfirmation) {
            return None;
        }
        let tool_name = tool_call.tool_name.as_deref()?;
        let toolkit = task_agents::toolkit_for_tool(tool_name, cx)?;
        let tool = toolkit.tools.iter().find(|tool| tool.name == tool_name)?;
        let request = tool_call
            .authorization_id()
            .and_then(|id| self.thread.read(cx).permission_request(id))?;
        let buttons = self.render_permission_buttons(
            self.thread.read(cx).session_id().clone(),
            self.is_first_tool_call(active_session_id, &tool_call.id, cx),
            request,
            entry_ix,
            focus_handle,
            self.sandbox_confusables_block_allow(tool_call, cx),
            cx,
        );

        let (risk, tone) = match tool.access {
            ToolAccess::AlwaysConfirm => (t!("agent_ui.dock_card.always_asks"), StatusTone::Error),
            ToolAccess::Act => (
                t!("agent_ui.dock_card.acts", dock = toolkit.name.clone()),
                StatusTone::Warning,
            ),
            ToolAccess::Read => (t!("agent_ui.dock_card.reads"), StatusTone::Success),
        };
        let colors = cx.theme().colors();
        let summary = tool_call.label.read(cx).source().trim().to_owned();
        let preview = tool_call
            .raw_input
            .as_ref()
            .and_then(preview_text)
            .map(|text| shorten_preview(&text));

        Some(
            v_flex()
                .when(layout == ToolCallLayout::Standalone, |this| {
                    this.ml_5().mr_5()
                })
                .mt_1()
                .mb_2()
                .rounded_lg()
                .border_1()
                .border_color(tone.color(cx).opacity(0.55))
                .bg(colors.element_background)
                .overflow_hidden()
                .child(
                    h_flex()
                        .items_start()
                        .gap_3()
                        .p_3()
                        .child(
                            div()
                                .flex_none()
                                .size(px(32.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(8.))
                                .bg(colors.element_hover)
                                .child(
                                    Icon::from_path(format!("icons/{}.svg", toolkit.icon))
                                        .size(IconSize::Small)
                                        .color(Color::Default),
                                ),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    Label::new(tool.title.clone())
                                        .size(LabelSize::Default)
                                        .weight(FontWeight::SEMIBOLD)
                                        .truncate(),
                                )
                                .when(!summary.is_empty(), |this| {
                                    this.child(
                                        Label::new(summary)
                                            .size(LabelSize::Small)
                                            .color(Color::Muted)
                                            .truncate(),
                                    )
                                }),
                        )
                        .child(status_pill(risk, tone, cx)),
                )
                .when_some(preview, |this, preview| {
                    this.child(
                        div().px_3().pb_3().child(
                            div()
                                .w_full()
                                .p_3()
                                .rounded_md()
                                .bg(colors.editor_background)
                                .text_size(rems_from_px(12_f32))
                                .font_buffer(cx)
                                .text_color(colors.text)
                                .child(preview),
                        ),
                    )
                })
                .child(
                    div()
                        .px_2()
                        .py_1p5()
                        .border_t_1()
                        .border_color(self.tool_card_border_color(cx))
                        .bg(self.tool_card_header_bg(cx))
                        .child(buttons),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{preview_text, shorten_preview};
    use serde_json::json;

    #[test]
    fn previews_what_the_dock_tool_runs() {
        assert_eq!(
            preview_text(&json!({"sql": " select 1 ", "limit": 5})).as_deref(),
            Some("select 1")
        );
        assert_eq!(
            preview_text(
                &json!({"operation": "POST /cobrancas/{id}/baixa", "body": {"motivo": "x"}})
            )
            .as_deref(),
            Some("POST /cobrancas/{id}/baixa\n{\n  \"motivo\": \"x\"\n}")
        );
        assert_eq!(
            preview_text(&json!({"operation": "GET /users", "body": null})).as_deref(),
            Some("GET /users")
        );
        assert_eq!(preview_text(&json!({"container": "trix-worker"})), None);
    }

    #[test]
    fn cuts_long_previews() {
        let long = (1..=20).map(|line| line.to_string()).collect::<Vec<_>>();
        let shown = shorten_preview(&long.join("\n"));
        assert_eq!(shown.lines().count(), 13);
        assert!(shown.ends_with('…'));
        assert_eq!(shorten_preview("a\nb"), "a\nb");
    }
}
