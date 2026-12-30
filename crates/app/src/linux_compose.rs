//! Explicitly submitted text only; no send-on-Enter or background retries.

use std::sync::Arc;

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window,
    base::input::{Input, InputState},
    div,
    prelude::FluentBuilder as _,
    px, rgb,
};
use net::api::{Client, Comment};

use super::button;

pub(super) const FLAG: &str = "--enable-actions";
const MAX_TEXT: usize = 1000;

#[derive(Clone)]
pub(super) enum Target {
    Chat(String),
    Post(String),
}

pub(super) enum Published {
    Message { id: String, text: String },
    Comment(Comment),
}

pub(super) struct Composer {
    client: Arc<Client>,
    target: Target,
    input: Entity<InputState>,
    pending: bool,
    status: &'static str,
}

impl EventEmitter<Published> for Composer {}

fn submitted_text(raw: &str) -> Option<String> {
    let text = raw.trim();
    (!text.is_empty() && text.chars().count() <= MAX_TEXT).then(|| text.to_owned())
}

impl Composer {
    pub(super) fn new(
        client: Arc<Client>,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = match target {
            Target::Chat(_) => "Write a message…",
            Target::Post(_) => "Write a comment…",
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        Self {
            client,
            target,
            input,
            pending: false,
            status: "",
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending {
            return;
        }
        let Some(text) = submitted_text(&self.input.read(cx).value()) else {
            self.status = "Enter between 1 and 1,000 characters.";
            cx.notify();
            return;
        };
        let target = self.target.clone();
        let client = self.client.clone();
        self.pending = true;
        self.input
            .update(cx, |input, cx| input.set_disabled(true, cx));
        self.status = "Sending…";
        cx.notify();
        let job = cx.background_executor().spawn(async move {
            match target {
                Target::Chat(id) => client.send_text(&id, &text).and_then(|id| {
                    if id.is_empty() {
                        Err("Missing confirmation ID".into())
                    } else {
                        Ok(Published::Message { id, text })
                    }
                }),
                Target::Post(id) => client.add_comment(&id, &text, None).map(Published::Comment),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |view, window, cx| {
                view.pending = false;
                view.input
                    .update(cx, |input, cx| input.set_disabled(false, cx));
                match result {
                    Ok(published) => {
                        view.input
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        view.status = "Sent.";
                        cx.emit(published);
                    }
                    Err(_) => {
                        view.status =
                            "Instagram didn’t confirm this. Refresh to check before retrying."
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Composer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = match self.target {
            Target::Chat(_) => "Send message",
            Target::Post(_) => "Post comment",
        };
        div()
            .px(px(14.))
            .py(px(8.))
            .bg(rgb(0x20242c))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(div().flex_1().child(Input::new(&self.input)))
                    .when(!self.pending, |d| {
                        d.child(
                            button("publish-text", label).on_click(
                                cx.listener(|view, _, window, cx| view.submit(window, cx)),
                            ),
                        )
                    }),
            )
            .when(!self.status.is_empty(), |d| {
                d.child(div().text_sm().text_color(rgb(0xb5becc)).child(self.status))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_blank_and_oversized_drafts() {
        assert_eq!(submitted_text("  hi 🌮  ").as_deref(), Some("hi 🌮"));
        assert!(submitted_text("  \n\t").is_none());
        assert!(submitted_text(&"🌮".repeat(MAX_TEXT)).is_some());
        assert!(submitted_text(&"x".repeat(MAX_TEXT + 1)).is_none());
    }
}
