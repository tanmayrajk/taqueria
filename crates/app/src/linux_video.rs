//! Explicit, local playback of signed MP4s. No autoplay or Instagram mutations.

use std::{io, path::Path, sync::Arc, time::Duration};

use gpui_kit::{
    Context, IntoElement, ObjectFit, ParentElement as _, Render, RenderImage,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, img,
    prelude::FluentBuilder as _, px, rgb,
};
use net::media::Player;
use tempfile::NamedTempFile;

use super::button;

pub(super) struct VideoViewer {
    url: String,
    title: String,
    media: Option<Arc<NamedTempFile>>,
    player: Option<Player>,
    playback_id: u64,
    frame: Option<Arc<RenderImage>>,
    progress: (u64, u64),
    ended: bool,
    busy: bool,
    status: String,
}

pub(super) fn post_video(post: &net::api::Post) -> Option<String> {
    (post.media_type == 2)
        .then(|| post.video_url.clone())
        .flatten()
}

pub(super) fn open_button<V: gpui_kit::EventEmitter<super::library::Open>>(
    id: impl Into<gpui_kit::ElementId>,
    url: String,
    title: String,
    cx: &Context<V>,
) -> impl IntoElement {
    button(id, "Open video").on_click(cx.listener(move |_, _, _, cx| {
        cx.emit(super::library::Open::Video {
            url: url.clone(),
            title: title.clone(),
        });
    }))
}

fn stage(url: &str) -> Result<Arc<NamedTempFile>, String> {
    let mut file = NamedTempFile::new().map_err(|_| "Couldn’t create temporary video file")?;
    net::cdn::stage_video(url, file.as_file_mut())?;
    Ok(Arc::new(file))
}

fn save_video(media: &Path, path: &Path) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = NamedTempFile::new_in(dir)?;
    io::copy(&mut std::fs::File::open(media)?, file.as_file_mut())?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).map_err(|err| err.error)?;
    Ok(())
}

impl VideoViewer {
    pub(super) fn new(url: String, title: String) -> Self {
        Self {
            url,
            title,
            media: None,
            player: None,
            playback_id: 0,
            frame: None,
            progress: (0, 0),
            ended: false,
            busy: false,
            status: "Play the video here or save the MP4. Video doesn’t autoplay.".into(),
        }
    }

    fn start(&mut self, save: bool, cx: &mut Context<Self>) {
        if self.busy || (!save && self.player.is_some()) {
            return;
        }
        self.busy = true;
        self.status = if save {
            "Choose where to save the MP4…"
        } else {
            "Preparing video…"
        }
        .into();
        cx.notify();
        let path = save.then(|| {
            let home = std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            let downloads = home.join("Downloads");
            cx.prompt_for_new_path(
                if downloads.is_dir() {
                    &downloads
                } else {
                    &home
                },
                Some("taqueria-video.mp4"),
            )
        });
        let cached = self.media.clone();
        let url = self.url.clone();
        cx.spawn(async move |this, cx| {
            let dest = match path {
                None => Ok(None),
                Some(dialog) => match dialog.await {
                    Ok(Ok(Some(path))) => Ok(Some(path)),
                    Ok(Ok(None)) => Err("Save canceled."),
                    _ => Err("Couldn’t open the system save dialog."),
                },
            };
            let result: Result<_, String> = async {
                let dest = dest?;
                if this
                    .update(cx, |view, cx| {
                        view.status = "Preparing video…".into();
                        cx.notify();
                    })
                    .is_err()
                {
                    return Err("Video preview closed.".into());
                }
                let media = match cached {
                    Some(media) => media,
                    None => {
                        cx.background_executor()
                            .spawn(async move { stage(&url) })
                            .await?
                    }
                };
                if let Some(dest) = dest {
                    let copy = media.clone();
                    cx.background_executor()
                        .spawn(async move { save_video(copy.path(), &dest) })
                        .await
                        .map_err(|err| match err.kind() {
                            io::ErrorKind::AlreadyExists => {
                                "That file already exists. Choose a different name."
                            }
                            _ => "Couldn’t write the MP4 to that folder.",
                        })?;
                }
                Ok(media)
            }
            .await;
            let Ok(playback_id) = this.update(cx, |view, cx| {
                view.busy = false;
                view.status = match result {
                    Ok(media) => {
                        view.media = Some(media.clone());
                        if save {
                            "MP4 saved.".into()
                        } else {
                            match Player::staged_video(media, 1080, 720) {
                                Ok(player) => {
                                    player.play();
                                    view.player = Some(player);
                                    view.progress = (0, 0);
                                    view.ended = false;
                                    view.playback_id += 1;
                                    "Opening video…".into()
                                }
                                Err(_) => {
                                    "Video engine unavailable. You can still save the MP4.".into()
                                }
                            }
                        }
                    }
                    Err(error) => error,
                };
                cx.notify();
                view.player
                    .as_ref()
                    .filter(|_| !save)
                    .map(|_| view.playback_id)
            }) else {
                return;
            };
            let Some(playback_id) = playback_id else {
                return;
            };
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                let Ok(true) = this.update(cx, |view, cx| {
                    if view.playback_id != playback_id {
                        return false;
                    }
                    let Some(player) = &view.player else {
                        return false;
                    };
                    if player.failed() {
                        view.player.take();
                        view.status =
                            "Couldn’t decode this video. Check the GStreamer playback plugins."
                                .into();
                        cx.notify();
                        return false;
                    }
                    let progress = player.progress();
                    if view.ended != player.ended() {
                        view.ended = player.ended();
                        cx.notify();
                    }
                    if let Some(frame) = player.take_frame() {
                        if let Some(image) =
                            ui::assets::bgra_to_render_image(frame.width, frame.height, frame.bgra)
                        {
                            if let Some(old) = view.frame.replace(image) {
                                cx.drop_image(old, None);
                            }
                        }
                        if view.status == "Opening video…" {
                            view.status = "Video preview".into();
                        }
                        cx.notify();
                    } else if progress.0 / 1000 != view.progress.0 / 1000
                        || progress.1 != view.progress.1
                    {
                        cx.notify();
                    }
                    view.progress = progress;
                    true
                }) else {
                    break;
                };
            }
        })
        .detach();
    }
}

impl Render for VideoViewer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .p(px(14.))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(div().text_lg().child(self.title.clone()))
            .child(self.status.clone())
            .when_some(self.frame.clone(), |d, frame| {
                d.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .bg(rgb(0x000000))
                        .child(img(frame).size_full().object_fit(ObjectFit::Contain)),
                )
            })
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .items_center()
                    .flex_wrap()
                    .when_some(self.player.as_ref(), |d, player| {
                        let label = if self.ended {
                            "Replay"
                        } else if player.is_playing() {
                            "Pause"
                        } else {
                            "Resume"
                        };
                        let time = |ms: u64| format!("{}:{:02}", ms / 60000, ms / 1000 % 60);
                        d.child(button("video-toggle", label).on_click(cx.listener(
                            |view, _, _, cx| {
                                if let Some(player) = &view.player {
                                    if player.is_playing() {
                                        player.pause();
                                    } else {
                                        player.play();
                                    }
                                }
                                cx.notify();
                            },
                        )))
                        .child(
                            button(
                                "video-mute",
                                if player.is_muted() { "Unmute" } else { "Mute" },
                            )
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(player) = &view.player {
                                    player.set_muted(!player.is_muted());
                                }
                                cx.notify();
                            })),
                        )
                        .when(self.progress.1 > 0, |d| {
                            d.child(
                                button("video-back-ten", "−10 seconds").on_click(cx.listener(
                                    |view, _, _, _| {
                                        if let Some(player) = &view.player {
                                            player.seek(view.progress.0.saturating_sub(10_000));
                                        }
                                    },
                                )),
                            )
                            .child(div().text_sm().child(format!(
                                "{} / {}",
                                time(self.progress.0),
                                time(self.progress.1)
                            )))
                            .child(
                                button("video-forward-ten", "+10 seconds").on_click(cx.listener(
                                    |view, _, _, _| {
                                        if let Some(player) = &view.player {
                                            player.seek(
                                                (view.progress.0 + 10_000)
                                                    .min(view.progress.1.saturating_sub(1)),
                                            );
                                        }
                                    },
                                )),
                            )
                        })
                        .child(button("video-stop", "Stop").on_click(cx.listener(
                            |view, _, window, cx| {
                                view.player.take();
                                if let Some(old) = view.frame.take() {
                                    cx.drop_image(old, Some(window));
                                }
                                view.status = "Playback stopped.".into();
                                cx.notify();
                            },
                        )))
                    })
                    .when(!self.busy && self.player.is_none(), |d| {
                        d.child(
                            button("video-play", "Play video")
                                .on_click(cx.listener(|view, _, _, cx| view.start(false, cx))),
                        )
                    })
                    .when(!self.busy, |d| {
                        d.child(
                            button("video-save", "Save MP4")
                                .on_click(cx.listener(|view, _, _, cx| view.start(true, cx))),
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_video_is_non_overwriting() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let dest = dir.path().join("video.mp4");
        std::fs::write(&source, b"local fixture").unwrap();
        save_video(&source, &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"local fixture");
        assert_eq!(
            save_video(&source, &dest).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(save_video(&source, &dir.path().join("missing/video.mp4")).is_err());
    }
}
