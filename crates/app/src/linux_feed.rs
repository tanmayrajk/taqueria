//! Native Linux preview. No live Windows shell or background polling is started here.

use std::{collections::HashSet, sync::Arc};

use gpui_kit::{
    App, AppContext as _, Bounds, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, KeyBinding, ObjectFit, ParentElement as _, Render, RenderImage,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, img, prelude::FluentBuilder as _, px, rgb, size,
};
use net::{
    Event, Net,
    api::{Client, Image, Post},
};

#[path = "linux_inbox.rs"]
mod inbox;
use inbox::Inbox;
#[path = "linux_explore.rs"]
mod explore;
use explore::Explore;
#[path = "linux_compose.rs"]
mod compose;
#[path = "linux_library.rs"]
mod library;
use library::Library;
#[path = "linux_browse.rs"]
mod browse;
use browse::Browse;
#[path = "linux_photo.rs"]
mod photo;
use photo::PhotoViewer;
#[path = "linux_video.rs"]
mod video;
use video::VideoViewer;

gpui_kit::actions!(
    linux_feed,
    [
        KeyHome,
        KeyInbox,
        KeySearch,
        KeyBrowse,
        KeyLibrary,
        KeyRefresh,
        KeyClosePhoto
    ]
);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Home,
    Inbox,
    Explore,
    Library,
    Browse,
    Photo,
}

const MAX_CARDS: usize = 48;

pub fn run() {
    let actions = std::env::args().any(|arg| arg == compose::FLAG);
    gpui_kit::application().run(move |cx: &mut App| {
        gpui_kit::init(cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-1", KeyHome, Some("LinuxFeed")),
            KeyBinding::new("ctrl-2", KeyInbox, Some("LinuxFeed")),
            KeyBinding::new("ctrl-k", KeySearch, Some("LinuxFeed")),
            KeyBinding::new("ctrl-3", KeyBrowse, Some("LinuxFeed")),
            KeyBinding::new("ctrl-4", KeyLibrary, Some("LinuxFeed")),
            KeyBinding::new("f5", KeyRefresh, Some("LinuxFeed")),
            KeyBinding::new("escape", KeyClosePhoto, Some("LinuxPhoto")),
        ]);
        let options = WindowOptions {
            app_id: Some("taqueria".into()),
            titlebar: Some(TitlebarOptions {
                title: Some(
                    if actions {
                        "taqueria — actions enabled"
                    } else {
                        "taqueria — read-only feed"
                    }
                    .into(),
                ),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(740.), px(860.)),
                cx,
            ))),
            window_min_size: Some(size(px(690.), px(360.))),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            let feed = cx.new(|cx| Feed::new(actions, cx));
            let focus = feed.read(cx).focus.clone();
            window.focus(&focus, cx);
            feed
        })
        .expect("open Linux feed window");
        cx.activate(true);
    });
}

struct Card {
    post: Post,
    slide: usize,
    photo: Option<Result<Arc<RenderImage>, ()>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Reaction {
    Like,
    Save,
}

struct Feed {
    actions: bool,
    focus: FocusHandle,
    photo: Option<Entity<PhotoViewer>>,
    video: Option<Entity<VideoViewer>>,
    photo_from: Option<Tab>,
    pending: HashSet<(String, Reaction)>,
    client: Arc<Client>,
    cards: Vec<Card>,
    cursor: Option<String>,
    inbox: Option<Entity<Inbox>>,
    explore: Option<Entity<Explore>>,
    library: Option<Entity<Library>>,
    browse: Option<Entity<Browse>>,
    return_tab: Option<Tab>,
    tab: Tab,
    status: &'static str,
    backend_error: Option<String>,
    host_stopped: bool,
    signed_in: bool,
    starting: bool,
    loading: bool,
    login_open: bool,
    generation: u64,
}

impl Feed {
    fn new(actions: bool, cx: &mut Context<Self>) -> Self {
        let (tx, rx) = async_channel::unbounded();
        let net = Net::start(Net::default_profile_dir(), move |event| {
            let _ = tx.try_send(event);
        });
        cx.spawn(async move |this, cx| {
            while let Ok(event) = rx.recv().await {
                if this.update(cx, |feed, cx| feed.event(event, cx)).is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |feed, cx| {
                feed.starting = false;
                feed.loading = false;
                feed.login_open = false;
                feed.signed_in = false;
                feed.host_stopped = true;
                feed.tab = Tab::Home;
                feed.backend_error.get_or_insert_with(|| {
                    "WebKitGTK stopped. Restart Taqueria to try again.".into()
                });
                cx.notify();
            });
        })
        .detach();
        Self {
            actions,
            focus: cx.focus_handle(),
            photo: None,
            video: None,
            photo_from: None,
            pending: HashSet::new(),
            client: Arc::new(Client::new(net)),
            cards: Vec::new(),
            cursor: None,
            inbox: None,
            explore: None,
            library: None,
            browse: None,
            return_tab: None,
            tab: Tab::Home,
            status: "Starting the Instagram session…",
            backend_error: None,
            host_stopped: false,
            signed_in: false,
            starting: true,
            loading: false,
            login_open: false,
            generation: 0,
        }
    }

    fn event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Ready { user_id } => {
                self.backend_error = None;
                self.starting = false;
                self.login_open = false;
                self.signed_in = user_id.is_some();
                self.pending.clear();
                self.inbox = None;
                self.explore = None;
                self.library = None;
                self.browse = None;
                self.photo = None;
                self.video = None;
                self.photo_from = None;
                self.return_tab = None;
                self.tab = Tab::Home;
                if self.signed_in {
                    self.client = Arc::new(Client::new(self.client.net().clone()));
                    self.refresh(cx);
                } else {
                    self.cards.clear();
                    self.cursor = None;
                    self.generation += 1;
                    self.status = "Sign in to load your home feed.";
                }
            }
            Event::LoginShown => {
                self.backend_error = None;
                self.status = "Finish signing in in the Instagram window.";
            }
            Event::LoginClosed => {
                self.login_open = false;
                self.status = "Sign-in window closed.";
            }
            Event::Failed(message) => {
                self.starting = false;
                self.login_open = false;
                self.loading = false;
                self.tab = Tab::Home;
                self.backend_error = Some(message);
            }
            _ => return,
        }
        cx.notify();
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.load_page(false, cx);
    }

    fn load_page(&mut self, append: bool, cx: &mut Context<Self>) {
        if !self.signed_in || self.loading || self.login_open || (append && self.cursor.is_none()) {
            return;
        }
        self.loading = true;
        self.status = if append {
            "Loading older posts…"
        } else {
            "Loading the home feed…"
        };
        let cursor = append.then(|| self.cursor.clone()).flatten();
        let client = self.client.clone();
        let job = cx
            .background_executor()
            .spawn(async move { client.feed(cursor.as_deref()) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let Ok((generation, photos)) = this.update(cx, |feed, cx| {
                feed.loading = false;
                let photos = match result {
                    Ok(page) => {
                        if !append {
                            feed.generation += 1;
                            feed.cards.clear();
                        }
                        let start = feed.cards.len();
                        for post in page.items {
                            if feed.cards.len() >= MAX_CARDS {
                                break;
                            }
                            if !feed.cards.iter().any(|card| card.post.id == post.id) {
                                feed.cards.push(Card {
                                    post,
                                    slide: 0,
                                    photo: None,
                                });
                            }
                        }
                        eprintln!("[linux-feed] loaded {} posts", feed.cards.len() - start);
                        feed.cursor = page
                            .next_cursor
                            .filter(|c| !append || feed.cursor.as_ref() != Some(c));
                        feed.status = if feed.cards.is_empty() {
                            "No posts in this page."
                        } else if feed.cards.len() >= MAX_CARDS {
                            feed.cursor = None;
                            "Preview limit reached · refresh to start over"
                        } else {
                            if feed.actions {
                                "Home feed · actions enabled"
                            } else {
                                "Home feed · read only"
                            }
                        };
                        feed.cards
                            .iter()
                            .enumerate()
                            .skip(start)
                            .filter_map(|(i, card)| Some((i, photo_url(card.image()?))))
                            .collect::<Vec<_>>()
                    }
                    Err(_) => {
                        feed.status = "Couldn't load the feed. Try Refresh or Sign in again.";
                        Vec::new()
                    }
                };
                cx.notify();
                (feed.generation, photos)
            }) else {
                return;
            };
            let expected = photos.len();
            let mut decoded = 0;
            for (i, url) in photos {
                let photo = cx
                    .background_executor()
                    .spawn(async move { load_photo(&url) })
                    .await;
                decoded += usize::from(photo.is_ok());
                let Ok(true) = this.update(cx, |feed, cx| {
                    if feed.generation != generation {
                        return false;
                    }
                    if let Some(card) = feed.cards.get_mut(i).filter(|card| card.slide == 0) {
                        card.photo = Some(photo);
                        cx.notify();
                    }
                    true
                }) else {
                    return;
                };
            }
            if expected != 0 {
                eprintln!("[linux-feed] decoded {decoded}/{expected} photos");
            }
        })
        .detach();
        cx.notify();
    }
}

impl Card {
    fn image(&self) -> Option<&Image> {
        self.post
            .slides
            .get(self.slide)
            .or_else(|| self.post.image.as_ref())
    }
}

impl Feed {
    fn change_slide(&mut self, index: usize, forward: bool, cx: &mut Context<Self>) {
        let Some(card) = self.cards.get_mut(index) else {
            return;
        };
        let slide = if forward {
            card.slide + 1
        } else {
            card.slide.saturating_sub(1)
        };
        let Some(image) = card.post.slides.get(slide) else {
            return;
        };
        let url = photo_url(image);
        card.slide = slide;
        card.photo = None;
        let generation = self.generation;
        let job = cx
            .background_executor()
            .spawn(async move { load_photo(&url) });
        cx.spawn(async move |this, cx| {
            let photo = job.await;
            let _ = this.update(cx, |feed, cx| {
                if feed.generation != generation {
                    return;
                }
                let Some(card) = feed.cards.get_mut(index).filter(|c| c.slide == slide) else {
                    return;
                };
                card.photo = Some(photo);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Feed {
    fn react(&mut self, index: usize, action: Reaction, cx: &mut Context<Self>) {
        if !self.actions || !self.signed_in || self.loading || self.login_open {
            return;
        }
        let Some(card) = self.cards.get(index) else {
            return;
        };
        let on = match action {
            Reaction::Like => !card.post.has_liked,
            Reaction::Save => card.post.has_saved != Some(true),
        };
        self.react_to_post(card.post.pk.clone(), action, on, false, cx);
    }

    fn react_to_post(
        &mut self,
        pk: String,
        action: Reaction,
        on: bool,
        from_profile: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.actions
            || !self.signed_in
            || self.login_open
            || pk.is_empty()
            || !pk.bytes().all(|b| b.is_ascii_digit())
            || !self.pending.insert((pk.clone(), action))
        {
            return;
        }
        if action == Reaction::Like {
            if let Some(explore) = &self.explore {
                explore.update(cx, |view, cx| view.like_pending(&pk, cx));
            }
        }
        let client = self.client.clone();
        let for_request = client.clone();
        let target = pk.clone();
        let job = cx.background_executor().spawn(async move {
            match action {
                Reaction::Like => for_request.set_like(&target, on),
                Reaction::Save => for_request.set_saved(&target, on),
            }
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |feed, cx| {
                if !Arc::ptr_eq(&feed.client, &client) {
                    return;
                }
                feed.pending.remove(&(pk.clone(), action));
                if action == Reaction::Like {
                    if let Some(explore) = &feed.explore {
                        explore.update(cx, |view, cx| {
                            view.like_finished(&pk, result.is_ok().then_some(on), from_profile, cx)
                        });
                    }
                }
                feed.status = if result.is_ok() {
                    for card in feed.cards.iter_mut().filter(|card| card.post.pk == pk) {
                        match action {
                            Reaction::Like => card.post.has_liked = on,
                            Reaction::Save => card.post.has_saved = Some(on),
                        }
                    }
                    match (action, on) {
                        (Reaction::Like, true) => "Liked.",
                        (Reaction::Like, false) => "Like removed.",
                        (Reaction::Save, true) => "Saved.",
                        (Reaction::Save, false) => "Removed from saved.",
                    }
                } else {
                    "Instagram didn’t confirm the change. Refresh to check before retrying."
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.client.net().shutdown();
    }
}

fn photo_url(image: &Image) -> String {
    image
        .smaller
        .iter()
        .find(|(w, _, _)| *w >= 640)
        .map_or(&image.url, |(_, _, url)| url)
        .clone()
}

fn decode_photo(url: &str) -> Result<image::DynamicImage, ()> {
    let bytes = net::cdn::get_image(url).map_err(|_| ())?;
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| ())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|_| ())
}

fn load_photo(url: &str) -> Result<Arc<RenderImage>, ()> {
    let rgba = decode_photo(url)?.thumbnail(720, 800).into_rgba8();
    Ok(ui::assets::rgba_to_render_image(rgba))
}

fn button(
    id: impl Into<gpui_kit::ElementId>,
    label: impl Into<gpui_kit::SharedString>,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    let label = label.into();
    div()
        .id(id)
        .role(gpui_kit::Role::Button)
        .aria_label(label.clone())
        .px(px(12.))
        .py(px(6.))
        .rounded(px(6.))
        .bg(rgb(0x333943))
        .hover(|b| b.bg(rgb(0x434c5a)))
        .cursor_pointer()
        .child(label)
}

impl Feed {
    fn select_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if tab != Tab::Photo {
            self.photo = None;
            self.video = None;
            self.photo_from = None;
        }
        self.tab = tab;
        cx.notify();
    }

    fn open_photo(&mut self, url: String, title: String, cx: &mut Context<Self>) {
        self.photo_from = Some(self.tab);
        self.video = None;
        self.photo = Some(cx.new(|cx| PhotoViewer::new(url, title, cx)));
        self.select_tab(Tab::Photo, cx);
    }

    fn close_photo(&mut self, cx: &mut Context<Self>) {
        if self.tab == Tab::Photo {
            self.select_tab(self.photo_from.unwrap_or(Tab::Home), cx);
        }
    }

    fn open_video(&mut self, url: String, title: String, cx: &mut Context<Self>) {
        self.photo_from = Some(self.tab);
        self.photo = None;
        self.video = Some(cx.new(|_| VideoViewer::new(url, title)));
        self.select_tab(Tab::Photo, cx);
    }

    fn open_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.signed_in {
            return;
        }
        if self.inbox.is_none() {
            let client = self.client.clone();
            let actions = self.actions;
            let view = cx.new(|cx| Inbox::new(client, actions, cx));
            cx.subscribe_in(
                &view,
                window,
                |feed, _, event: &library::Open, window, cx| {
                    feed.open_link(Tab::Inbox, event, window, cx)
                },
            )
            .detach();
            self.inbox = Some(view);
        }
        self.select_tab(Tab::Inbox, cx);
    }

    fn open_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.signed_in {
            return;
        }
        if self.library.is_none() {
            let client = self.client.clone();
            let actions = self.actions;
            let view = cx.new(|_| Library::new(client, actions));
            cx.subscribe_in(
                &view,
                window,
                |feed, _, event: &library::Open, window, cx| {
                    feed.open_link(Tab::Library, event, window, cx)
                },
            )
            .detach();
            self.library = Some(view);
        }
        self.select_tab(Tab::Library, cx);
    }

    fn open_browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.signed_in {
            return;
        }
        if self.browse.is_none() {
            let client = self.client.clone();
            let view = cx.new(|_| Browse::new(client));
            cx.subscribe_in(
                &view,
                window,
                |feed, _, event: &library::Open, window, cx| {
                    feed.open_link(Tab::Browse, event, window, cx);
                },
            )
            .detach();
            self.browse = Some(view);
        }
        self.select_tab(Tab::Browse, cx);
    }

    fn open_link(
        &mut self,
        from: Tab,
        event: &library::Open,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let library::Open::LikePost { pk, on } = event {
            self.react_to_post(pk.clone(), Reaction::Like, *on, true, cx);
            return;
        }
        if let library::Open::Video { url, title } = event {
            window.focus(&self.focus, cx);
            self.open_video(url.clone(), title.clone(), cx);
            return;
        }
        if let library::Open::Photo { url, title } = event {
            window.focus(&self.focus, cx);
            self.open_photo(url.clone(), title.clone(), cx);
            return;
        }
        if let library::Open::BookmarkRemoved(pk) = event {
            for card in self.cards.iter_mut().filter(|card| &card.post.pk == pk) {
                card.post.has_saved = Some(false);
            }
            cx.notify();
            return;
        }
        let explore = self.open_explore(window, cx);
        self.return_tab = Some(from);
        explore.update(cx, |view, cx| match event {
            library::Open::Profile { id, username } => {
                view.profile(id.clone(), username.clone(), cx)
            }
            library::Open::Comments(post) => view.comments(post, window, cx),
            library::Open::BookmarkRemoved(_)
            | library::Open::Photo { .. }
            | library::Open::Video { .. }
            | library::Open::LikePost { .. } => {}
        });
    }

    fn open_explore(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<Explore> {
        self.return_tab = None;
        self.select_tab(Tab::Explore, cx);
        if self.explore.is_none() {
            let client = self.client.clone();
            let actions = self.actions;
            let view = cx.new(|cx| Explore::new(client, actions, window, cx));
            cx.subscribe_in(
                &view,
                window,
                |feed, _, event: &library::Open, window, cx| {
                    feed.open_link(Tab::Explore, event, window, cx);
                },
            )
            .detach();
            self.explore = Some(view);
        }
        let view = self.explore.as_ref().unwrap().clone();
        view.update(cx, |view, cx| view.home(cx));
        cx.notify();
        view
    }
}

impl Render for Feed {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context(if self.tab == Tab::Photo {
                "LinuxFeed LinuxPhoto"
            } else {
                "LinuxFeed"
            })
            .track_focus(&self.focus)
            .on_action(cx.listener(|feed, _: &KeyHome, window, cx| {
                window.focus(&feed.focus, cx);
                feed.select_tab(Tab::Home, cx);
            }))
            .on_action(cx.listener(|feed, _: &KeyInbox, window, cx| {
                window.focus(&feed.focus, cx);
                feed.open_inbox(window, cx);
            }))
            .on_action(cx.listener(|feed, _: &KeySearch, window, cx| {
                if feed.signed_in {
                    feed.open_explore(window, cx)
                        .update(cx, |view, cx| view.focus_query(window, cx));
                }
            }))
            .on_action(cx.listener(|feed, _: &KeyBrowse, window, cx| {
                window.focus(&feed.focus, cx);
                feed.open_browse(window, cx);
            }))
            .on_action(cx.listener(|feed, _: &KeyLibrary, window, cx| {
                window.focus(&feed.focus, cx);
                feed.open_library(window, cx);
            }))
            .on_action(cx.listener(|feed, _: &KeyRefresh, _, cx| {
                if feed.tab == Tab::Home {
                    feed.refresh(cx);
                }
            }))
            .on_action(cx.listener(|feed, _: &KeyClosePhoto, _, cx| feed.close_photo(cx)))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x17191e))
            .text_color(rgb(0xe9edf3))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .p(px(14.))
                    .bg(rgb(0x20242c))
                    .child(div().flex_1().text_lg().child("Taqueria"))
                    .when(self.signed_in, |d| {
                        d.child(button("home-tab", "Home").on_click(cx.listener(
                            |feed, _, _, cx| {
                                feed.select_tab(Tab::Home, cx);
                            },
                        )))
                        .child(button("inbox-tab", "Inbox").on_click(cx.listener(
                            |feed, _, window, cx| {
                                feed.open_inbox(window, cx);
                            },
                        )))
                        .child(button("explore-tab", "Search").on_click(cx.listener(
                            |feed, _, window, cx| {
                                feed.open_explore(window, cx)
                                    .update(cx, |view, cx| view.focus_query(window, cx));
                            },
                        )))
                        .child(button("library-tab", "Library").on_click(
                            cx.listener(|feed, _, window, cx| feed.open_library(window, cx)),
                        ))
                        .child(button("browse-tab", "Browse").on_click(
                            cx.listener(|feed, _, window, cx| feed.open_browse(window, cx)),
                        ))
                    })
                    .when(
                        self.tab == Tab::Home
                            && self.signed_in
                            && !self.loading
                            && !self.login_open,
                        |d| {
                            d.child(
                                button("refresh", "Refresh")
                                    .on_click(cx.listener(|feed, _, _, cx| feed.refresh(cx))),
                            )
                        },
                    )
                    .when(
                        self.tab == Tab::Home
                            && !self.starting
                            && !self.host_stopped
                            && self.pending.is_empty()
                            && !self.login_open
                            && !self.loading,
                        |d| {
                            d.child(
                                button(
                                    "sign-in",
                                    if self.signed_in {
                                        "Sign in again"
                                    } else {
                                        "Sign in"
                                    },
                                )
                                .on_click(cx.listener(
                                    |feed, _, _, cx| {
                                        feed.login_open = true;
                                        feed.client.net().show_login();
                                        cx.notify();
                                    },
                                )),
                            )
                        },
                    )
                    .child(crate::linux_caption_controls(window)),
            )
            .when(self.tab == Tab::Photo, |d| {
                d.child(
                    div()
                        .px(px(14.))
                        .pt(px(8.))
                        .child(button("close-photo", "Back").on_click(cx.listener(
                            |feed, _, window, cx| {
                                window.focus(&feed.focus, cx);
                                feed.close_photo(cx);
                            },
                        ))),
                )
                .children(self.photo.clone())
                .children(self.video.clone())
            })
            .when(self.tab == Tab::Inbox, |d| d.children(self.inbox.clone()))
            .when(self.tab == Tab::Library, |d| {
                d.children(self.library.clone())
            })
            .when(self.tab == Tab::Browse, |d| d.children(self.browse.clone()))
            .when(self.tab == Tab::Explore, |d| {
                d.when_some(self.return_tab, |d, back| {
                    d.child(
                        div().px(px(14.)).pt(px(8.)).child(
                            button(
                                "return-to-source",
                                if back == Tab::Browse {
                                    "Back to Browse"
                                } else {
                                    "Back to Library"
                                },
                            )
                            .on_click(cx.listener(
                                move |feed, _, _, cx| {
                                    feed.tab = back;
                                    cx.notify();
                                },
                            )),
                        ),
                    )
                })
                .children(self.explore.clone())
            })
            .when(self.tab == Tab::Home, |d| {
                d.child(
                    div()
                        .px(px(14.))
                        .py(px(8.))
                        .text_sm()
                        .text_color(rgb(0xb5becc))
                        .child(
                            self.backend_error
                                .as_deref()
                                .unwrap_or(self.status)
                                .to_owned(),
                        ),
                )
                .child(
                    div()
                        .id("linux-feed")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(px(14.))
                        .pb(px(20.))
                        .child(
                            div()
                                .mx_auto()
                                .w_full()
                                .max_w(px(620.))
                                .flex()
                                .flex_col()
                                .gap(px(14.))
                                .children(self.cards.iter().enumerate().map(|(index, card)| {
                                    let author =
                                        (card.post.user_id.clone(), card.post.username.clone());
                                    let post = card.post.clone();
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.))
                                        .rounded(px(8.))
                                        .bg(rgb(0x23272f))
                                        .p(px(12.))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(
                                                    button(
                                                        ("feed-author", index),
                                                        format!("@{}", card.post.username),
                                                    )
                                                    .on_click(cx.listener(
                                                        move |feed, _, window, cx| {
                                                            if author.0.is_empty() {
                                                                return;
                                                            }
                                                            feed.open_explore(window, cx).update(
                                                                cx,
                                                                |view, cx| {
                                                                    view.profile(
                                                                        author.0.clone(),
                                                                        author.1.clone(),
                                                                        cx,
                                                                    )
                                                                },
                                                            );
                                                        },
                                                    )),
                                                )
                                                .when(!card.post.pk.is_empty(), |d| {
                                                    d.child(
                                                        button(
                                                            ("feed-comments", index),
                                                            "Comments",
                                                        )
                                                        .on_click(cx.listener(
                                                            move |feed, _, window, cx| {
                                                                feed.open_explore(window, cx)
                                                                    .update(cx, |view, cx| {
                                                                        view.comments(
                                                                            &post, window, cx,
                                                                        )
                                                                    });
                                                            },
                                                        )),
                                                    )
                                                }),
                                        )
                                        .when_some(card.image(), |d, image| {
                                            let url = image.url.clone();
                                            let title = format!("@{}", card.post.username);
                                            d.child(
                                                button(("view-feed-photo", index), "View photo")
                                                    .on_click(cx.listener(
                                                        move |feed, _, window, cx| {
                                                            window.focus(&feed.focus, cx);
                                                            feed.open_photo(
                                                                url.clone(),
                                                                title.clone(),
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                        })
                                        .when_some(video::post_video(&card.post), |d, url| {
                                            let title = format!("Video by @{}", card.post.username);
                                            d.child(
                                                button(("view-feed-video", index), "Open video")
                                                    .on_click(cx.listener(
                                                        move |feed, _, window, cx| {
                                                            window.focus(&feed.focus, cx);
                                                            feed.open_video(
                                                                url.clone(),
                                                                title.clone(),
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                        })
                                        .when(card.image().is_some(), |d| match &card.photo {
                                            Some(Ok(photo)) => {
                                                let size = photo.size(0);
                                                d.child(
                                                    img(photo.clone())
                                                        .w_full()
                                                        .h(px((590. * size.height.0 as f32
                                                            / size.width.0.max(1) as f32)
                                                            .clamp(150., 560.)))
                                                        .object_fit(ObjectFit::Contain),
                                                )
                                            }
                                            Some(Err(())) => {
                                                d.child(div().text_sm().child("Photo unavailable"))
                                            }
                                            None => {
                                                d.child(div().text_sm().child("Loading photo…"))
                                            }
                                        })
                                        .when(card.post.media_type == 2, |d| {
                                            d.child(
                                                div().text_sm().child(
                                                    "Video preview · playback not available",
                                                ),
                                            )
                                        })
                                        .when(card.post.slides.len() > 1, |d| {
                                            d.child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(8.))
                                                    .when(card.slide > 0, |row| {
                                                        row.child(
                                                            button(
                                                                ("slide-prev", index),
                                                                "Previous",
                                                            )
                                                            .on_click(cx.listener(
                                                                move |feed, _, _, cx| {
                                                                    feed.change_slide(
                                                                        index, false, cx,
                                                                    )
                                                                },
                                                            )),
                                                        )
                                                    })
                                                    .child(div().text_sm().child(format!(
                                                        "{} / {}",
                                                        card.slide + 1,
                                                        card.post.slides.len()
                                                    )))
                                                    .when(
                                                        card.slide + 1 < card.post.slides.len(),
                                                        |row| {
                                                            row.child(
                                                                button(
                                                                    ("slide-next", index),
                                                                    "Next",
                                                                )
                                                                .on_click(cx.listener(
                                                                    move |feed, _, _, cx| {
                                                                        feed.change_slide(
                                                                            index, true, cx,
                                                                        )
                                                                    },
                                                                )),
                                                            )
                                                        },
                                                    ),
                                            )
                                        })
                                        .when(
                                            self.actions
                                                && !card.post.pk.is_empty()
                                                && !self.loading
                                                && !self.login_open,
                                            |d| {
                                                let pk = &card.post.pk;
                                                let like_label = if card.post.has_liked {
                                                    "Unlike"
                                                } else {
                                                    "Like"
                                                };
                                                let save_label =
                                                    if card.post.has_saved == Some(true) {
                                                        "Unsave"
                                                    } else {
                                                        "Save"
                                                    };
                                                d.child(
                                                    div()
                                                        .flex()
                                                        .gap(px(8.))
                                                        .when(
                                                            self.pending.contains(&(
                                                                pk.clone(),
                                                                Reaction::Like,
                                                            )),
                                                            |d| {
                                                                d.child(
                                                                    div().child("Updating like…"),
                                                                )
                                                            },
                                                        )
                                                        .when(
                                                            !self.pending.contains(&(
                                                                pk.clone(),
                                                                Reaction::Like,
                                                            )),
                                                            |d| {
                                                                d.child(
                                                                    button(
                                                                        ("post-like", index),
                                                                        like_label,
                                                                    )
                                                                    .on_click(cx.listener(
                                                                        move |feed, _, _, cx| {
                                                                            feed.react(
                                                                                index,
                                                                                Reaction::Like,
                                                                                cx,
                                                                            )
                                                                        },
                                                                    )),
                                                                )
                                                            },
                                                        )
                                                        .when(
                                                            self.pending.contains(&(
                                                                pk.clone(),
                                                                Reaction::Save,
                                                            )),
                                                            |d| {
                                                                d.child(
                                                                    div().child("Updating saved…"),
                                                                )
                                                            },
                                                        )
                                                        .when(
                                                            !self.pending.contains(&(
                                                                pk.clone(),
                                                                Reaction::Save,
                                                            )),
                                                            |d| {
                                                                d.child(
                                                                    button(
                                                                        ("post-save", index),
                                                                        save_label,
                                                                    )
                                                                    .on_click(cx.listener(
                                                                        move |feed, _, _, cx| {
                                                                            feed.react(
                                                                                index,
                                                                                Reaction::Save,
                                                                                cx,
                                                                            )
                                                                        },
                                                                    )),
                                                                )
                                                            },
                                                        ),
                                                )
                                            },
                                        )
                                        .when(!card.post.caption.is_empty(), |d| {
                                            d.child(
                                                div().text_sm().child(card.post.caption.clone()),
                                            )
                                        })
                                }))
                                .when(self.cursor.is_some() && !self.loading, |col| {
                                    col.child(button("feed-older", "Load older posts").on_click(
                                        cx.listener(|feed, _, _, cx| feed.load_page(true, cx)),
                                    ))
                                }),
                        ),
                )
            })
    }
}
