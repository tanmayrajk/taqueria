//! Conversations and opt-in text replies. Reading never marks a conversation seen.

use std::sync::Arc;

use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled as _, Window, div, prelude::FluentBuilder as _,
    px, rgb,
};
use net::api::{Client, DirectMessage, InboxThread, Page, parse_inbox};

use super::{
    button,
    compose::{Composer, Published, Target},
};

pub(super) struct Inbox {
    client: Arc<Client>,
    actions: bool,
    composer: Option<Entity<Composer>>,
    threads: Vec<InboxThread>,
    more_threads: Option<String>,
    open: Option<InboxThread>,
    messages: Vec<DirectMessage>,
    older: Option<String>,
    loading: bool,
    error: bool,
    request: u64,
}

impl Inbox {
    pub(super) fn new(client: Arc<Client>, actions: bool, cx: &mut Context<Self>) -> Self {
        let mut inbox = Self {
            client,
            actions,
            composer: None,
            threads: Vec::new(),
            more_threads: None,
            open: None,
            messages: Vec::new(),
            older: None,
            loading: false,
            error: false,
            request: 0,
        };
        inbox.load_threads(false, cx);
        inbox
    }

    fn begin(&mut self, cx: &mut Context<Self>) -> u64 {
        self.request += 1;
        self.loading = true;
        self.error = false;
        cx.notify();
        self.request
    }

    fn load_threads(&mut self, append: bool, cx: &mut Context<Self>) {
        if self.loading || (append && self.more_threads.is_none()) {
            return;
        }
        let cursor = append.then(|| self.more_threads.clone()).flatten();
        let request = self.begin(cx);
        let client = self.client.clone();
        let job = cx.background_executor().spawn(async move {
            if let Some(cursor) = cursor.as_deref() {
                client
                    .inbox_raw_after(Some(cursor))
                    .map(|v| parse_inbox(&v))
            } else {
                client.inbox()
            }
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |inbox, cx| {
                if inbox.request != request {
                    return;
                }
                inbox.loading = false;
                match result {
                    Ok(Page { items, next_cursor }) => {
                        if !append {
                            inbox.threads.clear();
                        }
                        for item in items {
                            if !inbox.threads.iter().any(|old| old.id == item.id) {
                                inbox.threads.push(item);
                            }
                        }
                        inbox.more_threads = next_cursor
                            .filter(|c| !append || inbox.more_threads.as_ref() != Some(c));
                    }
                    Err(_) => inbox.error = true,
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_thread(&mut self, thread: InboxThread, window: &mut Window, cx: &mut Context<Self>) {
        self.composer = None;
        if self.actions && !thread.id.is_empty() && thread.id.bytes().all(|b| b.is_ascii_digit()) {
            let client = self.client.clone();
            let target = Target::Chat(thread.id.clone());
            let composer = cx.new(|cx| Composer::new(client, target, window, cx));
            cx.subscribe(
                &composer,
                |inbox: &mut Self, _, published: &Published, cx| {
                    let (Published::Message { id, text }, Some(thread)) =
                        (published, inbox.open.as_ref())
                    else {
                        return;
                    };
                    if !inbox.messages.iter().any(|old| old.id == *id) {
                        inbox.request += 1;
                        inbox.loading = false;
                        inbox.messages.insert(
                            0,
                            DirectMessage {
                                id: id.clone(),
                                text: Some(text.clone()),
                                sender_fbid: thread.viewer_fbid.clone(),
                                sender_username: "You".into(),
                                ..Default::default()
                            },
                        );
                        cx.notify();
                    }
                },
            )
            .detach();
            self.composer = Some(composer);
        }
        self.open = Some(thread);
        self.messages.clear();
        self.older = None;
        self.load_messages(false, cx);
    }

    fn load_messages(&mut self, append: bool, cx: &mut Context<Self>) {
        let Some(id) = self.open.as_ref().map(|t| t.id.clone()) else {
            return;
        };
        let cursor = append.then(|| self.older.clone()).flatten();
        if append && (self.loading || cursor.is_none()) {
            return;
        }
        let request = self.begin(cx);
        let client = self.client.clone();
        let job = cx
            .background_executor()
            .spawn(async move { client.messages_page(&id, cursor.as_deref()) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |inbox, cx| {
                if inbox.request != request {
                    return;
                }
                inbox.loading = false;
                match result {
                    Ok((items, next)) => {
                        if !append {
                            inbox.messages.clear();
                        }
                        for item in items {
                            if !inbox.messages.iter().any(|old| old.id == item.id) {
                                inbox.messages.push(item);
                            }
                        }
                        inbox.older = next.filter(|c| !append || inbox.older.as_ref() != Some(c));
                    }
                    Err(_) => inbox.error = true,
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn title(thread: &InboxThread) -> String {
    if !thread.title.is_empty() {
        thread.title.clone()
    } else if !thread.usernames.is_empty() {
        thread.usernames.join(", ")
    } else {
        "Conversation".into()
    }
}

fn message_text(message: &DirectMessage) -> &str {
    if message.view_once.is_some() {
        "Disappearing media · not opened"
    } else if let Some(text) = message.text.as_deref().filter(|t| !t.is_empty()) {
        text
    } else if !message.snippet.is_empty() {
        &message.snippet
    } else if let Some(media) = &message.media {
        if media.video {
            "Video attachment"
        } else {
            "Image attachment"
        }
    } else {
        "Attachment · preview unavailable"
    }
}

impl gpui_kit::EventEmitter<super::library::Open> for Inbox {}

impl Render for Inbox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = if self.loading {
            "Loading…"
        } else if self.error {
            "Instagram didn’t return this page. Try Refresh."
        } else if self.open.is_some() && self.messages.is_empty() {
            "No messages returned."
        } else if self.open.is_none() && self.threads.is_empty() {
            "No conversations returned."
        } else if self.open.is_some() {
            if self.actions {
                "Newest messages first · sending enabled"
            } else {
                "Read only · newest messages first"
            }
        } else {
            "Open a conversation to view it · no read receipts"
        };
        let mut rows = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .mx_auto()
            .max_w(px(700.))
            .w_full();
        let open = self.open.is_some();
        if let Some(thread) = &self.open {
            rows = rows.children(self.messages.iter().enumerate().map(|(i, msg)| {
                let sender =
                    if !thread.viewer_fbid.is_empty() && msg.sender_fbid == thread.viewer_fbid {
                        "You"
                    } else if !msg.sender_name.is_empty() {
                        &msg.sender_name
                    } else if !msg.sender_username.is_empty() {
                        &msg.sender_username
                    } else {
                        "Participant"
                    };
                div()
                    .rounded(px(8.))
                    .p(px(10.))
                    .bg(rgb(0x23272f))
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(0xb5becc))
                            .child(sender.to_owned()),
                    )
                    .child(div().child(message_text(msg).to_owned()))
                    .when_some(
                        msg.media
                            .as_ref()
                            .filter(|media| msg.view_once.is_none() && !media.url.is_empty()),
                        |d, media| {
                            let url = media.url.clone();
                            let title = format!("Image from {sender}");
                            let label = if media.video {
                                "View thumbnail"
                            } else {
                                "View photo"
                            };
                            d.child(button(("inbox-photo", i), label).on_click(cx.listener(
                                move |_, _, _, cx| {
                                    cx.emit(super::library::Open::Photo {
                                        url: url.clone(),
                                        title: title.clone(),
                                    })
                                },
                            )))
                        },
                    )
                    .when_some(
                        msg.media
                            .as_ref()
                            .filter(|_| msg.view_once.is_none())
                            .and_then(|media| media.video_url.clone()),
                        |d, url| {
                            d.child(super::video::open_button(
                                ("inbox-video", i),
                                url,
                                format!("Video from {sender}"),
                                cx,
                            ))
                        },
                    )
            }));
        } else {
            rows = rows.children(self.threads.iter().enumerate().map(|(i, thread)| {
                let item = thread.clone();
                div()
                    .id(("linux-thread", i))
                    .rounded(px(8.))
                    .p(px(12.))
                    .bg(rgb(0x23272f))
                    .hover(|d| d.bg(rgb(0x333943)))
                    .cursor_pointer()
                    .child(title(thread))
                    .when(thread.unread, |d| {
                        d.child(div().text_sm().text_color(rgb(0xb5becc)).child("Unread"))
                    })
                    .on_click(cx.listener(move |inbox, _, window, cx| {
                        inbox.open_thread(item.clone(), window, cx)
                    }))
            }));
        }
        rows = rows.when(
            !self.loading
                && if open {
                    self.older.is_some()
                } else {
                    self.more_threads.is_some()
                },
            |rows| {
                rows.child(
                    button(
                        "inbox-more",
                        if open {
                            "Older messages"
                        } else {
                            "More conversations"
                        },
                    )
                    .on_click(cx.listener(move |inbox, _, _, cx| {
                        if open {
                            inbox.load_messages(true, cx)
                        } else {
                            inbox.load_threads(true, cx)
                        }
                    })),
                )
            },
        );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(14.))
                    .py(px(8.))
                    .when(open, |d| {
                        d.child(button("inbox-back", "Back").on_click(cx.listener(
                            |inbox, _, _, cx| {
                                inbox.request += 1;
                                inbox.open = None;
                                inbox.composer = None;
                                inbox.messages.clear();
                                inbox.loading = false;
                                inbox.error = false;
                                cx.notify();
                            },
                        )))
                    })
                    .child(
                        div().flex_1().child(
                            self.open
                                .as_ref()
                                .map_or_else(|| "Conversations".into(), title),
                        ),
                    )
                    .when(!self.loading, |d| {
                        d.child(button("inbox-refresh", "Refresh").on_click(cx.listener(
                            move |inbox, _, _, cx| {
                                if open {
                                    inbox.load_messages(false, cx)
                                } else {
                                    inbox.load_threads(false, cx)
                                }
                            },
                        )))
                    }),
            )
            .child(
                div()
                    .px(px(14.))
                    .pb(px(8.))
                    .text_sm()
                    .text_color(rgb(0xb5becc))
                    .child(status),
            )
            .child(
                div()
                    .id(if open {
                        "inbox-messages"
                    } else {
                        "inbox-threads"
                    })
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(14.))
                    .pb(px(16.))
                    .child(rows),
            )
            .when(!self.loading && !self.error, |d| {
                d.children(self.composer.clone())
            })
    }
}
