//! People search, profiles and top-level comments; writing is opt-in.

use std::sync::Arc;

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Render, RenderImage, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Window,
    base::input::{Input, InputEvent, InputState},
    div, img,
    prelude::FluentBuilder as _,
    px, rgb,
};
use net::api::{Client, Comment, Post, Profile, UserRef};

use super::{
    button,
    compose::{Composer, Published, Target},
    load_photo, photo_url,
};

enum Screen {
    Search,
    Profile {
        handle: String,
        data: Option<Profile>,
        posts: Option<Vec<ProfilePost>>,
    },
    Comments {
        author: String,
        count: u64,
        rows: Vec<Comment>,
        composer: Option<Entity<Composer>>,
        loaded: bool,
    },
}

struct ProfilePost {
    post: Post,
    photo: Option<Arc<RenderImage>>,
}

pub(super) struct Explore {
    client: Arc<Client>,
    actions: bool,
    input: Entity<InputState>,
    people: Vec<UserRef>,
    screen: Screen,
    history: Vec<Screen>,
    status: &'static str,
    request: u64,
    pending_likes: std::collections::HashSet<String>,
}

impl EventEmitter<super::library::Open> for Explore {}

impl Explore {
    pub(super) fn new(
        client: Arc<Client>,
        actions: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search by name or username"));
        cx.subscribe(&input, |this: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.search(cx);
            }
        })
        .detach();
        Self {
            client,
            actions,
            input,
            people: Vec::new(),
            screen: Screen::Search,
            history: Vec::new(),
            status: "Enter a name or username.",
            request: 0,
            pending_likes: Default::default(),
        }
    }

    pub(super) fn focus_query(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub(super) fn home(&mut self, cx: &mut Context<Self>) {
        self.request += 1;
        self.history.clear();
        self.screen = Screen::Search;
        self.status = if self.people.is_empty() {
            "Enter a name or username."
        } else {
            "People"
        };
        cx.notify();
    }

    fn enter(&mut self, screen: Screen, status: &'static str, cx: &mut Context<Self>) -> u64 {
        self.history
            .push(std::mem::replace(&mut self.screen, screen));
        self.status = status;
        self.request += 1;
        cx.notify();
        self.request
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        if let Some(screen) = self.history.pop() {
            self.request += 1;
            self.screen = screen;
            self.status = match &self.screen {
                Screen::Search if self.people.is_empty() => "Enter a name or username.",
                Screen::Search => "People",
                Screen::Profile { posts: None, .. } => "Posts unavailable in this preview.",
                Screen::Profile { .. } => "Recent posts",
                Screen::Comments { .. } => "Top-level comments · read only",
            };
            cx.notify();
        }
    }

    pub(super) fn like_pending(&mut self, pk: &str, cx: &mut Context<Self>) {
        self.pending_likes.insert(pk.into());
        cx.notify();
    }

    pub(super) fn like_finished(
        &mut self,
        pk: &str,
        value: Option<bool>,
        from_profile: bool,
        cx: &mut Context<Self>,
    ) {
        self.pending_likes.remove(pk);
        if let Some(on) = value {
            for screen in std::iter::once(&mut self.screen).chain(self.history.iter_mut()) {
                if let Screen::Profile {
                    posts: Some(posts), ..
                } = screen
                {
                    for row in posts.iter_mut().filter(|row| row.post.pk == pk) {
                        row.post.has_liked = on;
                    }
                }
            }
        }
        if from_profile && matches!(self.screen, Screen::Profile { .. }) {
            self.status = match value {
                Some(true) => "Liked.",
                Some(false) => "Like removed.",
                None => {
                    "Instagram didn’t confirm the change. Reopen the profile to check before retrying."
                }
            };
        }
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.screen, Screen::Search) {
            return;
        }
        let query = self
            .input
            .read(cx)
            .value()
            .trim()
            .trim_start_matches('@')
            .trim()
            .to_owned();
        if query.is_empty() || query.len() > 150 {
            self.request += 1;
            self.people.clear();
            self.status = "Enter a name or username (up to 150 bytes).";
            cx.notify();
            return;
        }
        self.request += 1;
        let id = self.request;
        self.status = "Searching Instagram…";
        self.people.clear();
        cx.notify();
        let client = self.client.clone();
        let job = cx
            .background_executor()
            .spawn(async move { client.search_users(&query) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                if view.request != id {
                    return;
                }
                view.status = match result {
                    Ok(people) => {
                        view.people = people;
                        if view.people.is_empty() {
                            "No matching people."
                        } else {
                            "People"
                        }
                    }
                    Err(_) => "Couldn't complete the search. Try again.",
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn profile(&mut self, user_id: String, handle: String, cx: &mut Context<Self>) {
        let id = self.enter(
            Screen::Profile {
                handle: handle.clone(),
                data: None,
                posts: None,
            },
            "Loading profile…",
            cx,
        );
        let client = self.client.clone();
        let job = cx.background_executor().spawn(async move {
            let profile = client.profile(&user_id);
            let canonical = profile
                .as_ref()
                .map_or(handle.as_str(), |p| p.username.as_str());
            let posts = client.user_posts(canonical, None);
            (profile, posts)
        });
        cx.spawn(async move |this, cx| {
            let (profile, page) = job.await;
            let Ok(Some(photos)) = this.update(cx, |view, cx| {
                if view.request != id {
                    return None;
                }
                let Screen::Profile { posts, data, .. } = &mut view.screen else {
                    return None;
                };
                *data = profile.ok();
                *posts = page.ok().map(|page| {
                    page.items
                        .into_iter()
                        .map(|post| ProfilePost { post, photo: None })
                        .collect()
                });
                view.status = match posts {
                    Some(rows) if !rows.is_empty() => "Recent posts",
                    Some(_) if data.as_ref().is_some_and(|p| p.is_private) => {
                        "No posts available from this private profile."
                    }
                    Some(_) => "No posts returned.",
                    None => "Couldn't load this profile's posts.",
                };
                cx.notify();
                Some(
                    posts
                        .as_ref()
                        .into_iter()
                        .flatten()
                        .enumerate()
                        .filter_map(|(i, row)| Some((i, photo_url(row.post.image.as_ref()?))))
                        .collect::<Vec<_>>(),
                )
            }) else {
                return;
            };
            for (i, url) in photos {
                let photo = cx
                    .background_executor()
                    .spawn(async move { load_photo(&url).ok() })
                    .await;
                let Ok(true) = this.update(cx, |view, cx| {
                    if view.request != id {
                        return false;
                    }
                    if let Screen::Profile {
                        posts: Some(rows), ..
                    } = &mut view.screen
                    {
                        if let Some(row) = rows.get_mut(i) {
                            row.photo = photo;
                        }
                        cx.notify();
                    }
                    true
                }) else {
                    break;
                };
            }
        })
        .detach();
    }

    pub(super) fn comments(&mut self, post: &Post, window: &mut Window, cx: &mut Context<Self>) {
        let pk = post.pk.clone();
        let composer = if self.actions && !pk.is_empty() && pk.bytes().all(|b| b.is_ascii_digit()) {
            let client = self.client.clone();
            let target = Target::Post(pk.clone());
            let composer = cx.new(|cx| Composer::new(client, target, window, cx));
            cx.subscribe(
                &composer,
                |view: &mut Self, emitter, published: &Published, cx| {
                    let Published::Comment(comment) = published else {
                        return;
                    };
                    let Screen::Comments {
                        rows,
                        count,
                        composer: Some(active),
                        ..
                    } = &mut view.screen
                    else {
                        return;
                    };
                    if active != &emitter || rows.iter().any(|row| row.id == comment.id) {
                        return;
                    }
                    rows.insert(0, comment.clone());
                    *count = count.saturating_add(1);
                    view.status = "Comment posted.";
                    cx.notify();
                },
            )
            .detach();
            Some(composer)
        } else {
            None
        };
        let id = self.enter(
            Screen::Comments {
                author: post.username.clone(),
                count: post.comment_count,
                rows: Vec::new(),
                composer,
                loaded: false,
            },
            "Loading comments…",
            cx,
        );
        let client = self.client.clone();
        let job = cx
            .background_executor()
            .spawn(async move { client.comments(&pk) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                if view.request != id {
                    return;
                }
                let Screen::Comments { rows, loaded, .. } = &mut view.screen else {
                    return;
                };
                view.status = match result {
                    Ok(comments) => {
                        *loaded = true;
                        *rows = comments;
                        if rows.is_empty() {
                            "No comments returned."
                        } else {
                            if view.actions {
                                "Top-level comments · posting enabled"
                            } else {
                                "Top-level comments · read only"
                            }
                        }
                    }
                    Err(_) => "Couldn't load the comments for this post.",
                };
                cx.notify();
            });
        })
        .detach();
    }
}

fn item() -> gpui_kit::Div {
    div().rounded(px(8.)).p(px(10.)).bg(rgb(0x23272f))
}

impl Render for Explore {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .mx_auto()
            .max_w(px(700.))
            .w_full();
        match &self.screen {
            Screen::Search => {
                rows = rows
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().flex_1().child(Input::new(&self.input)))
                            .child(
                                button("search-submit", "Search")
                                    .on_click(cx.listener(|view, _, _, cx| view.search(cx))),
                            ),
                    )
                    .children(self.people.iter().enumerate().map(|(i, user)| {
                        let (id, handle) = (user.pk.clone(), user.username.clone());
                        item()
                            .id(("search-person", i))
                            .cursor_pointer()
                            .hover(|d| d.bg(rgb(0x333943)))
                            .child(format!("@{}", user.username))
                            .when(!user.full_name.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(0xb5becc))
                                        .child(user.full_name.clone()),
                                )
                            })
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.profile(id.clone(), handle.clone(), cx)
                            }))
                    }));
            }
            Screen::Profile {
                handle,
                data,
                posts,
            } => {
                rows = rows
                    .child(
                        item()
                            .child(div().text_lg().child(format!(
                                "@{}",
                                data.as_ref().map_or(handle.as_str(), |p| &p.username)
                            )))
                            .when_some(data.as_ref(), |d, p| {
                                d.child(p.full_name.clone())
                                    .child(div().text_sm().child(p.biography.clone()))
                                    .child(div().text_sm().text_color(rgb(0xb5becc)).child(
                                        format!(
                                            "{} posts · {} followers · {} following",
                                            p.posts, p.followers, p.following
                                        ),
                                    ))
                            }),
                    )
                    .children(posts.iter().flatten().enumerate().map(|(i, row)| {
                        let post = row.post.clone();
                        item()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .when_some(super::video::post_video(&row.post), |d, url| {
                                d.child(super::video::open_button(
                                    ("profile-video", i),
                                    url,
                                    format!("Video by @{}", row.post.username),
                                    cx,
                                ))
                            })
                            .when_some(row.post.image.as_ref(), |d, image| {
                                let url = image.url.clone();
                                let title = format!("@{}", row.post.username);
                                d.child(button(("view-profile-photo", i), "View photo").on_click(
                                    cx.listener(move |_, _, _, cx| {
                                        cx.emit(super::library::Open::Photo {
                                            url: url.clone(),
                                            title: title.clone(),
                                        });
                                    }),
                                ))
                            })
                            .when_some(row.photo.clone(), |d, photo| {
                                d.child(
                                    img(photo)
                                        .w_full()
                                        .h(px(320.))
                                        .object_fit(ObjectFit::Contain),
                                )
                            })
                            .when(!row.post.caption.is_empty(), |d| {
                                d.child(div().text_sm().child(row.post.caption.clone()))
                            })
                            .when(
                                self.actions
                                    && !row.post.pk.is_empty()
                                    && row.post.pk.bytes().all(|b| b.is_ascii_digit()),
                                |d| {
                                    let pk = row.post.pk.clone();
                                    let on = !row.post.has_liked;
                                    if self.pending_likes.contains(&pk) {
                                        d.child(div().text_sm().child("Updating like…"))
                                    } else {
                                        d.child(
                                            button(
                                                ("profile-like", i),
                                                if on { "Like" } else { "Unlike" },
                                            )
                                            .on_click(
                                                cx.listener(move |_, _, _, cx| {
                                                    cx.emit(super::library::Open::LikePost {
                                                        pk: pk.clone(),
                                                        on,
                                                    })
                                                }),
                                            ),
                                        )
                                    }
                                },
                            )
                            .when(!row.post.pk.is_empty(), |d| {
                                d.child(button(("profile-comments", i), "Comments").on_click(
                                    cx.listener(move |view, _, window, cx| {
                                        view.comments(&post, window, cx)
                                    }),
                                ))
                            })
                    }));
            }
            Screen::Comments {
                author,
                count,
                rows: comments,
                ..
            } => {
                rows = rows
                    .child(item().child(format!("@{author} · {count} comments")))
                    .children(comments.iter().map(|comment| {
                        item()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(0xb5becc))
                                    .child(format!("@{}", comment.username)),
                            )
                            .child(if comment.text.is_empty() {
                                "Attachment · preview unavailable".into()
                            } else {
                                comment.text.clone()
                            })
                    }));
            }
        }
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(8.))
                    .when(!self.history.is_empty(), |d| {
                        d.child(
                            button("explore-back", "Back")
                                .on_click(cx.listener(|view, _, _, cx| view.back(cx))),
                        )
                    })
                    .child(div().text_sm().text_color(rgb(0xb5becc)).child(self.status)),
            )
            .child(
                div()
                    .id(match self.screen {
                        Screen::Search => "people-search",
                        Screen::Profile { .. } => "profile-posts",
                        Screen::Comments { .. } => "post-comments",
                    })
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(14.))
                    .pb(px(16.))
                    .child(rows),
            )
            .when_some(
                match &self.screen {
                    Screen::Comments {
                        composer,
                        loaded: true,
                        ..
                    } => composer.clone(),
                    _ => None,
                },
                |d, composer| d.child(composer),
            )
    }
}
