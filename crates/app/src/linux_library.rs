//! On-demand saved posts and activity. Nothing here writes to Instagram.

use std::{collections::HashSet, sync::Arc};

use gpui_kit::{
    Context, EventEmitter, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _,
    Render, RenderImage, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window,
    div, img, prelude::FluentBuilder as _, px, rgb,
};
use net::api::{Activity, Client, Post};

use super::{button, load_photo, photo_url};

#[derive(Clone, PartialEq, Eq)]
enum Section {
    Overview,
    Saved,
    Collections,
    Collection { id: String, title: String },
    Activity,
}

impl Section {
    fn title(&self) -> &str {
        match self {
            Self::Overview => "Library",
            Self::Saved => "Saved posts",
            Self::Collections => "Collections",
            Self::Collection { title, .. } => title,
            Self::Activity => "Recent activity",
        }
    }
}

struct SavedPost {
    post: Post,
    thumbnail: Option<Arc<RenderImage>>,
}

enum Page {
    Empty,
    Saved(Vec<SavedPost>, Option<String>),
    Collections(Vec<(String, String)>),
    Activity(Vec<Activity>),
}

pub(super) enum Open {
    Profile { id: String, username: String },
    Comments(Arc<Post>),
    BookmarkRemoved(String),
    LikePost { pk: String, on: bool },
    Photo { url: String, title: String },
    Video { url: String, title: String },
}

pub(super) struct Library {
    client: Arc<Client>,
    actions: bool,
    pending_removals: HashSet<String>,
    section: Section,
    page: Page,
    loading: bool,
    failed: bool,
    generation: u64,
}

impl EventEmitter<Open> for Library {}

impl Library {
    pub(super) fn new(client: Arc<Client>, actions: bool) -> Self {
        Self {
            client,
            actions,
            pending_removals: HashSet::new(),
            section: Section::Overview,
            page: Page::Empty,
            loading: false,
            failed: false,
            generation: 0,
        }
    }

    fn remove_bookmark(&mut self, pk: String, cx: &mut Context<Self>) {
        if !self.actions
            || self.loading
            || !matches!(self.section, Section::Saved)
            || pk.is_empty()
            || !pk.bytes().all(|b| b.is_ascii_digit())
            || !self.pending_removals.insert(pk.clone())
        {
            return;
        }
        let client = self.client.clone();
        let target = pk.clone();
        let job = cx
            .background_executor()
            .spawn(async move { client.set_saved(&target, false) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |view, cx| {
                view.pending_removals.remove(&pk);
                if result.is_ok() {
                    if let Page::Saved(posts, _) = &mut view.page {
                        if let Some(removed) = posts.iter_mut().find(|row| row.post.pk == pk) {
                            removed.post.has_saved = Some(false);
                        }
                    }
                    cx.emit(Open::BookmarkRemoved(pk));
                } else {
                    view.failed = true;
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn select(&mut self, section: Section, cx: &mut Context<Self>) {
        self.page = Page::Empty;
        self.section = section;
        self.load(false, cx);
    }

    fn load(&mut self, append: bool, cx: &mut Context<Self>) {
        if self.loading && append {
            return;
        }
        let after = if append {
            match &self.page {
                Page::Saved(_, Some(cursor)) => Some(cursor.clone()),
                _ => return,
            }
        } else {
            None
        };
        let requested = after.clone();
        self.generation += 1;
        self.failed = false;
        self.loading = self.section != Section::Overview;
        cx.notify();
        if !self.loading {
            return;
        }
        let generation = self.generation;
        let section = self.section.clone();
        let client = self.client.clone();
        let job = cx.background_executor().spawn(async move {
            let saved = |id| {
                client.saved_page(id, after.as_deref()).map(|page| {
                    Page::Saved(
                        page.items
                            .into_iter()
                            .map(|post| SavedPost {
                                post,
                                thumbnail: None,
                            })
                            .collect(),
                        page.next_cursor,
                    )
                })
            };
            match section {
                Section::Overview => Ok(Page::Empty),
                Section::Saved => saved(None),
                Section::Collection { id, .. } => saved(Some(&id)),
                Section::Collections => client.collections().map(|items| {
                    Page::Collections(items.into_iter().map(|(id, name, _)| (id, name)).collect())
                }),
                Section::Activity => client.activity().map(Page::Activity),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let Ok(Some(photos)) = this.update(cx, |view, cx| {
                if view.generation != generation {
                    return None;
                }
                view.loading = false;
                match result {
                    Ok(Page::Saved(incoming, next)) => {
                        let mut posts = if append {
                            match std::mem::replace(&mut view.page, Page::Empty) {
                                Page::Saved(posts, _) => posts,
                                _ => Vec::new(),
                            }
                        } else {
                            Vec::new()
                        };
                        for post in incoming {
                            if posts.len() >= 60 {
                                break;
                            }
                            if !posts.iter().any(|old| old.post.pk == post.post.pk) {
                                posts.push(post);
                            }
                        }
                        let cursor = next
                            .filter(|next| posts.len() < 60 && requested.as_ref() != Some(next));
                        view.page = Page::Saved(posts, cursor);
                    }
                    Ok(page) => view.page = page,
                    Err(_) => view.failed = true,
                }
                cx.notify();
                let photos = match (&view.page, view.failed) {
                    (Page::Saved(posts, _), false) => posts
                        .iter()
                        .enumerate()
                        .filter(|(_, row)| row.thumbnail.is_none())
                        .filter_map(|(i, row)| Some((i, photo_url(row.post.image.as_ref()?))))
                        .collect(),
                    _ => Vec::new(),
                };
                Some(photos)
            }) else {
                return;
            };
            for (i, url) in photos {
                let thumbnail = cx
                    .background_executor()
                    .spawn(async move { load_photo(&url).ok() })
                    .await;
                let Ok(true) = this.update(cx, |view, cx| {
                    if view.generation != generation {
                        return false;
                    }
                    if let Page::Saved(posts, _) = &mut view.page {
                        if let Some(row) = posts.get_mut(i) {
                            row.thumbnail = thumbnail;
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
}

fn item() -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .rounded(px(8.))
        .p(px(12.))
        .bg(rgb(0x23272f))
}

impl Render for Library {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .mx_auto()
            .max_w(px(700.))
            .w_full();
        if self.section == Section::Overview {
            for (id, section, detail) in [
                (
                    "saved-overview",
                    Section::Saved,
                    "See posts you’ve already bookmarked.",
                ),
                (
                    "collections-overview",
                    Section::Collections,
                    "Browse your saved collections.",
                ),
                (
                    "activity-overview",
                    Section::Activity,
                    "Read your recent notifications without marking them as seen.",
                ),
            ] {
                let label = section.title().to_owned();
                rows = rows.child(
                    item()
                        .child(button(id, label).on_click(
                            cx.listener(move |view, _, _, cx| view.select(section.clone(), cx)),
                        ))
                        .child(div().text_sm().text_color(rgb(0xb5becc)).child(detail)),
                );
            }
        }
        let status = if self.loading {
            "Loading…"
        } else if self.failed {
            "Couldn't load this list. Try Refresh."
        } else {
            match &self.page {
                Page::Saved(posts, _) if posts.is_empty() => "No saved posts returned.",
                Page::Saved(posts, _) if posts.len() >= 60 => {
                    "Showing the 60 most recent saved posts."
                }
                Page::Collections(items) if items.is_empty() => "No collections returned.",
                Page::Activity(items) if items.is_empty() => "No activity returned.",
                _ => "Read only",
            }
        };
        rows =
            match &self.page {
                Page::Empty => rows,
                Page::Collections(items) => {
                    rows.children(items.iter().enumerate().map(|(i, (id, title))| {
                        let section = Section::Collection {
                            id: id.clone(),
                            title: if title.is_empty() {
                                "Untitled collection".into()
                            } else {
                                title.clone()
                            },
                        };
                        button(("collection-item", i), section.title().to_owned()).on_click(
                            cx.listener(move |view, _, _, cx| view.select(section.clone(), cx)),
                        )
                    }))
                }
                Page::Activity(items) => {
                    rows.children(items.iter().enumerate().map(|(i, activity)| {
                        let (id, username) = (activity.user_id.clone(), activity.username.clone());
                        item()
                            .child(activity.text.clone())
                            .when(activity.is_new, |row| {
                                row.child(div().text_sm().text_color(rgb(0xb5becc)).child("New"))
                            })
                            .when(!id.is_empty() && !username.is_empty(), |row| {
                                row.child(
                                    button(("activity-profile", i), format!("@{username}"))
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(Open::Profile {
                                                id: id.clone(),
                                                username: username.clone(),
                                            })
                                        })),
                                )
                            })
                    }))
                }
                Page::Saved(posts, _) => rows.children(posts.iter().enumerate().map(|(i, row)| {
                    let post = &row.post;
                    let (id, username) = (post.user_id.clone(), post.username.clone());
                    let post_for_comments = Arc::new(post.clone());
                    let pk = post.pk.clone();
                    let pending = self.pending_removals.contains(&pk);
                    item()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    button(("saved-author", i), format!("@{}", post.username))
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            if !id.is_empty() && !username.is_empty() {
                                                cx.emit(Open::Profile {
                                                    id: id.clone(),
                                                    username: username.clone(),
                                                });
                                            }
                                        })),
                                )
                                .when(!post.pk.is_empty(), |d| {
                                    d.child(button(("saved-comments", i), "Comments").on_click(
                                        cx.listener(move |_, _, _, cx| {
                                            cx.emit(Open::Comments(post_for_comments.clone()))
                                        }),
                                    ))
                                }),
                        )
                        .when(
                            self.actions && matches!(self.section, Section::Saved),
                            |row| {
                                if post.has_saved == Some(false) {
                                    row.child(div().text_sm().child("Removed from saved"))
                                } else if pending {
                                    row.child(div().text_sm().child("Removing…"))
                                } else {
                                    row.child(
                                        button(("remove-bookmark", i), "Remove from saved")
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.remove_bookmark(pk.clone(), cx)
                                            })),
                                    )
                                }
                            },
                        )
                        .when_some(super::video::post_video(post), |d, url| {
                            d.child(super::video::open_button(
                                ("saved-video", i),
                                url,
                                format!("Video by @{}", post.username),
                                cx,
                            ))
                        })
                        .when_some(post.image.as_ref(), |d, image| {
                            let url = image.url.clone();
                            let title = format!("@{}", post.username);
                            d.child(button(("saved-view-photo", i), "View photo").on_click(
                                cx.listener(move |_, _, _, cx| {
                                    cx.emit(Open::Photo {
                                        url: url.clone(),
                                        title: title.clone(),
                                    });
                                }),
                            ))
                        })
                        .when_some(row.thumbnail.clone(), |d, photo| {
                            d.child(
                                img(photo)
                                    .w_full()
                                    .h(px(360.))
                                    .object_fit(ObjectFit::Contain),
                            )
                        })
                        .when(!post.caption.is_empty(), |d| {
                            d.child(div().text_sm().child(post.caption.clone()))
                        })
                })),
            };
        rows = rows.when(
            !self.loading && matches!(&self.page, Page::Saved(_, Some(_))),
            |rows| {
                rows.child(
                    button("saved-more", "Load more saved posts")
                        .on_click(cx.listener(|view, _, _, cx| view.load(true, cx))),
                )
            },
        );
        let back = if matches!(self.section, Section::Collection { .. }) {
            Section::Collections
        } else {
            Section::Overview
        };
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
                    .when(self.section != Section::Overview, |d| {
                        d.child(button("library-back", "Back").on_click(
                            cx.listener(move |view, _, _, cx| view.select(back.clone(), cx)),
                        ))
                    })
                    .child(div().flex_1().child(self.section.title().to_owned()))
                    .when(!self.loading && self.section != Section::Overview, |d| {
                        d.child(
                            button("library-refresh", "Refresh")
                                .on_click(cx.listener(|view, _, _, cx| view.load(false, cx))),
                        )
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
                    .id("linux-library")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(14.))
                    .pb(px(16.))
                    .child(rows),
            )
    }
}
