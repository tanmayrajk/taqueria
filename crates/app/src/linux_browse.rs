//! Read-only Stories, Explore and Reels. No autoplay or seen mutations.

use std::sync::Arc;

use gpui_kit::{
    Context, EventEmitter, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Render, RenderImage, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window,
    div, img, prelude::FluentBuilder as _, px, rgb,
};
use net::api::{Client, Post, TrayReel};

use super::{button, library::Open, load_photo, photo_url};
const GRID_LIMIT: usize = 36;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Start,
    Stories,
    Explore,
    Reels,
}

impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Start => "Browse",
            Self::Stories => "Stories",
            Self::Explore => "Explore",
            Self::Reels => "Reels",
        }
    }
}

struct Preview {
    post: Post,
    image: Option<Result<Arc<RenderImage>, ()>>,
}

struct Story {
    username: String,
    frames: Vec<Preview>,
    selected: usize,
    request: u64,
}

pub(super) struct Browse {
    client: Arc<Client>,
    mode: Mode,
    tray: Vec<TrayReel>,
    story: Option<Story>,
    posts: Vec<Preview>,
    next: Option<String>,
    loading: bool,
    error: bool,
    request: u64,
}

impl EventEmitter<Open> for Browse {}

impl Browse {
    pub(super) fn new(client: Arc<Client>) -> Self {
        Self {
            client,
            mode: Mode::Start,
            tray: Vec::new(),
            story: None,
            posts: Vec::new(),
            next: None,
            loading: false,
            error: false,
            request: 0,
        }
    }

    fn select(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.request += 1;
        self.mode = mode;
        self.tray.clear();
        self.story = None;
        self.posts.clear();
        self.next = None;
        self.loading = false;
        self.error = false;
        match mode {
            Mode::Stories => self.load_tray(cx),
            Mode::Explore | Mode::Reels => self.load_grid(false, cx),
            Mode::Start => cx.notify(),
        }
    }

    fn begin(&mut self, cx: &mut Context<Self>) -> u64 {
        self.request += 1;
        self.loading = true;
        self.error = false;
        cx.notify();
        self.request
    }

    fn load_tray(&mut self, cx: &mut Context<Self>) {
        let version = self.begin(cx);
        let client = self.client.clone();
        let job = cx
            .background_executor()
            .spawn(async move { client.story_tray() });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                if view.request != version {
                    return;
                }
                view.loading = false;
                match result {
                    Ok(stories) => view.tray = stories,
                    Err(_) => view.error = true,
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_story(&mut self, reel: TrayReel, cx: &mut Context<Self>) {
        if reel.id.is_empty() || !reel.id.bytes().all(|b| b.is_ascii_digit()) {
            return;
        }
        let request = self.begin(cx);
        self.story = Some(Story {
            username: reel.username,
            frames: Vec::new(),
            selected: 0,
            request,
        });
        let client = self.client.clone();
        let job = cx
            .background_executor()
            .spawn(async move { client.story_reel(&reel.id) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                if view.request != request {
                    return;
                }
                view.loading = false;
                match result {
                    Ok(frames) => {
                        if let Some(story) = view.story.as_mut() {
                            story.frames = frames
                                .into_iter()
                                .map(|post| Preview { post, image: None })
                                .collect();
                        }
                        view.load_frame(cx);
                    }
                    Err(_) => view.error = true,
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_frame(&mut self, cx: &mut Context<Self>) {
        let Some(story) = self.story.as_ref() else {
            return;
        };
        let index = story.selected;
        let request = story.request;
        let Some(url) = story
            .frames
            .get(index)
            .filter(|item| item.image.is_none())
            .and_then(|item| item.post.image.as_ref())
            .map(photo_url)
        else {
            return;
        };
        let job = cx
            .background_executor()
            .spawn(async move { load_photo(&url) });
        cx.spawn(async move |this, cx| {
            let image = job.await;
            let _ = this.update(cx, |view, cx| {
                if let Some(frame) = view
                    .story
                    .as_mut()
                    .filter(|story| story.request == request)
                    .and_then(|story| story.frames.get_mut(index))
                {
                    frame.image = Some(image);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn move_story(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(story) = self.story.as_mut() else {
            return;
        };
        if story.frames.is_empty() {
            return;
        }
        story.selected = if forward {
            (story.selected + 1).min(story.frames.len() - 1)
        } else {
            story.selected.saturating_sub(1)
        };
        self.load_frame(cx);
        cx.notify();
    }

    fn load_grid(&mut self, append: bool, cx: &mut Context<Self>) {
        if self.loading || (append && self.next.is_none()) {
            return;
        }
        let mode = self.mode;
        if !matches!(mode, Mode::Explore | Mode::Reels) {
            return;
        }
        let after = if append { self.next.clone() } else { None };
        let requested = after.clone();
        let request = self.begin(cx);
        let client = self.client.clone();
        let job = cx.background_executor().spawn(async move {
            if mode == Mode::Explore {
                client.explore(after.as_deref())
            } else {
                client.reels(after.as_deref())
            }
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let Ok(Some(photos)) = this.update(cx, |view, cx| {
                if view.request != request {
                    return None;
                }
                view.loading = false;
                match result {
                    Ok(page) => {
                        if !append {
                            view.posts.clear();
                        }
                        for post in page.items {
                            if view.posts.len() >= GRID_LIMIT {
                                break;
                            }
                            if !view.posts.iter().any(|old| old.post.id == post.id) {
                                view.posts.push(Preview { post, image: None });
                            }
                        }
                        view.next = page.next_cursor.filter(|cursor| {
                            requested.as_ref() != Some(cursor) && view.posts.len() < GRID_LIMIT
                        });
                    }
                    Err(_) => view.error = true,
                }
                cx.notify();
                Some(
                    view.posts
                        .iter()
                        .enumerate()
                        .filter(|(_, row)| row.image.is_none())
                        .filter_map(|(i, row)| Some((i, photo_url(row.post.image.as_ref()?))))
                        .collect::<Vec<_>>(),
                )
            }) else {
                return;
            };
            for (i, url) in photos {
                let image = cx
                    .background_executor()
                    .spawn(async move { load_photo(&url) })
                    .await;
                let Ok(true) = this.update(cx, |view, cx| {
                    if view.request != request {
                        return false;
                    }
                    if let Some(row) = view.posts.get_mut(i) {
                        row.image = Some(image);
                    }
                    cx.notify();
                    true
                }) else {
                    break;
                };
            }
        })
        .detach();
    }
}

fn picture(row: &Preview, height: f32) -> impl IntoElement {
    let base = div().w_full().h(px(height)).bg(rgb(0x191d24));
    match &row.image {
        Some(Ok(image)) => base.child(
            img(image.clone())
                .size_full()
                .object_fit(ObjectFit::Contain),
        ),
        Some(Err(())) => base.child(div().p(px(8.)).child("Image unavailable")),
        None if row.post.image.is_some() => base.child(div().p(px(8.)).child("Loading image…")),
        None => base.child(div().p(px(8.)).child("No preview image")),
    }
}

fn item() -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .rounded(px(8.))
        .p(px(12.))
        .bg(rgb(0x23272f))
}

impl Render for Browse {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .mx_auto()
            .max_w(px(750.))
            .w_full();
        let mut status = match self.mode {
            Mode::Start => "Choose what to browse.",
            Mode::Stories => "Story previews · no seen receipts",
            Mode::Explore => "Suggested posts · read only",
            Mode::Reels => "Video previews · no autoplay",
        };
        if let Some(story) = &self.story {
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        button("story-back", "Back to stories").on_click(cx.listener(
                            |view, _, _, cx| {
                                view.request += 1;
                                view.story = None;
                                view.error = false;
                                view.loading = false;
                                cx.notify();
                            },
                        )),
                    )
                    .child(format!("@{}", story.username)),
            );
            if let Some(frame) = story.frames.get(story.selected) {
                rows = rows.child(
                    item()
                        .child(picture(frame, 480.))
                        .when_some(frame.post.image.as_ref(), |d, image| {
                            let url = image.url.clone();
                            let title = format!("@{}", story.username);
                            d.child(
                                button("view-story-photo", "View photo").on_click(cx.listener(
                                    move |_, _, _, cx| {
                                        cx.emit(Open::Photo {
                                            url: url.clone(),
                                            title: title.clone(),
                                        });
                                    },
                                )),
                            )
                        })
                        .when_some(super::video::post_video(&frame.post), |d, url| {
                            d.child(super::video::open_button(
                                "story-video",
                                url,
                                format!("Video by @{}", frame.post.username),
                                cx,
                            ))
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .when(story.selected > 0, |d| {
                                    d.child(button("story-prev", "Previous").on_click(
                                        cx.listener(|view, _, _, cx| view.move_story(false, cx)),
                                    ))
                                })
                                .child(format!("{} / {}", story.selected + 1, story.frames.len()))
                                .when(story.selected + 1 < story.frames.len(), |d| {
                                    d.child(button("story-next", "Next").on_click(
                                        cx.listener(|view, _, _, cx| view.move_story(true, cx)),
                                    ))
                                }),
                        ),
                );
            } else if !self.loading && !self.error {
                status = "No story frames returned.";
            }
        } else {
            rows = rows.child(
                div().flex().gap(px(8.)).children(
                    [Mode::Stories, Mode::Explore, Mode::Reels]
                        .into_iter()
                        .enumerate()
                        .map(|(i, mode)| {
                            button(("browse-mode", i), mode.label())
                                .on_click(cx.listener(move |view, _, _, cx| view.select(mode, cx)))
                        }),
                ),
            );
            if self.mode == Mode::Stories {
                rows = rows.children(self.tray.iter().enumerate().map(|(i, reel)| {
                    let label = format!(
                        "@{}{}",
                        reel.username,
                        if reel.seen { "" } else { " · New" }
                    );
                    let reel = reel.clone();
                    button(("browse-story", i), label).on_click(
                        cx.listener(move |view, _, _, cx| view.open_story(reel.clone(), cx)),
                    )
                }));
                if self.tray.is_empty() && !self.loading {
                    status = "No active stories returned.";
                }
            } else if self.mode != Mode::Start {
                rows = rows.child(div().flex().flex_wrap().gap(px(10.)).children(
                    self.posts.iter().enumerate().map(|(i, row)| {
                        let post = Arc::new(row.post.clone());
                        let (id, username) = (post.user_id.clone(), post.username.clone());
                        item()
                            .w(px(300.))
                            .child(picture(row, 230.))
                            .when_some(super::video::post_video(post.as_ref()), |d, url| {
                                d.child(super::video::open_button(
                                    ("browse-video", i),
                                    url,
                                    format!("Video by @{}", post.username),
                                    cx,
                                ))
                            })
                            .when_some(post.image.as_ref(), |d, image| {
                                let url = image.url.clone();
                                let title = format!("@{}", post.username);
                                d.child(button(("view-browse-photo", i), "View photo").on_click(
                                    cx.listener(move |_, _, _, cx| {
                                        cx.emit(Open::Photo {
                                            url: url.clone(),
                                            title: title.clone(),
                                        });
                                    }),
                                ))
                            })
                            .child(
                                button(("browse-author", i), format!("@{}", post.username))
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        if !id.is_empty() {
                                            cx.emit(Open::Profile {
                                                id: id.clone(),
                                                username: username.clone(),
                                            });
                                        }
                                    })),
                            )
                            .when(!post.caption.is_empty(), |d| {
                                d.child(div().text_sm().child(post.caption.clone()))
                            })
                            .when(!post.pk.is_empty(), |d| {
                                d.child(button(("browse-comments", i), "Comments").on_click(
                                    cx.listener(move |_, _, _, cx| {
                                        cx.emit(Open::Comments(post.clone()))
                                    }),
                                ))
                            })
                    }),
                ));
                if self.posts.is_empty() && !self.loading {
                    status = "No posts returned.";
                } else if self.posts.len() >= GRID_LIMIT {
                    status = "Showing the first 36 previews.";
                }
                rows = rows.when(!self.loading && self.next.is_some(), |rows| {
                    rows.child(
                        button("browse-more", "Load more")
                            .on_click(cx.listener(|view, _, _, cx| view.load_grid(true, cx))),
                    )
                });
            }
        }
        if self.loading {
            status = "Loading…";
        }
        if self.error {
            status =
                "Instagram didn’t return this page. Select the section or story again to retry.";
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(14.))
                    .py(px(8.))
                    .text_sm()
                    .text_color(rgb(0xb5becc))
                    .child(status),
            )
            .child(
                div()
                    .id(if self.story.is_some() {
                        "story-preview"
                    } else {
                        self.mode.label()
                    })
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(14.))
                    .pb(px(16.))
                    .child(rows),
            )
    }
}
