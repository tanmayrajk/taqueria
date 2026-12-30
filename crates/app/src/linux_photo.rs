//! Bounded photo viewer and local PNG export. No Instagram mutations.

use std::{io::Write, path::Path, sync::Arc};

use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Render,
    RenderImage, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, div, img,
    prelude::FluentBuilder as _, px, rgb,
};

use super::{button, decode_photo};

pub(super) struct PhotoViewer {
    title: String,
    pixels: Option<Arc<image::RgbaImage>>,
    rendered: Option<Arc<RenderImage>>,
    status: &'static str,
    exporting: bool,
    actual_size: bool,
}

impl PhotoViewer {
    pub(super) fn new(url: String, title: String, cx: &mut Context<Self>) -> Self {
        let job = cx.background_executor().spawn(async move {
            decode_photo(&url).map(|image| {
                let pixels = image.into_rgba8();
                let rendered = ui::assets::rgba_to_render_image(pixels.clone());
                (Arc::new(pixels), rendered)
            })
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |viewer, cx| {
                if let Ok((pixels, rendered)) = result {
                    viewer.rendered = Some(rendered);
                    viewer.pixels = Some(pixels);
                    viewer.status = "Photo preview";
                } else {
                    viewer.status = "Couldn’t load this photo. It may have expired.";
                }
                cx.notify();
            });
        })
        .detach();
        Self {
            title,
            pixels: None,
            rendered: None,
            status: "Loading full-size photo…",
            exporting: false,
            actual_size: false,
        }
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        if self.exporting {
            return;
        }
        let Some(pixels) = self.pixels.clone() else {
            return;
        };
        self.exporting = true;
        cx.notify();
        let home = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let downloads = home.join("Downloads");
        let dir = if downloads.is_dir() {
            &downloads
        } else {
            &home
        };
        let path = cx.prompt_for_new_path(dir, Some("taqueria-photo.png"));
        cx.spawn(async move |this, cx| {
            let status = match path.await {
                Ok(Ok(Some(path))) => {
                    let result = cx
                        .background_executor()
                        .spawn(async move { export_png(&pixels, &path) })
                        .await;
                    match result {
                        Ok(()) => "PNG exported.",
                        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                            "That file already exists. Choose a different name."
                        }
                        Err(_) => "Couldn’t write the PNG to that folder.",
                    }
                }
                Ok(Ok(None)) => "Photo preview",
                _ => "Couldn’t open the system save dialog.",
            };
            let _ = this.update(cx, |viewer, cx| {
                viewer.exporting = false;
                viewer.status = status;
                cx.notify();
            });
        })
        .detach();
    }
}

fn export_png(pixels: &image::RgbaImage, path: &Path) -> std::io::Result<()> {
    use image::{ImageEncoder as _, codecs::png::PngEncoder};
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut staged = tempfile::NamedTempFile::new_in(dir)?;
    PngEncoder::new(staged.as_file_mut())
        .write_image(
            pixels.as_raw(),
            pixels.width(),
            pixels.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(std::io::Error::other)?;
    staged.flush()?;
    // Publish only a complete PNG; never replace existing files or follow destination symlinks.
    staged
        .persist_noclobber(path)
        .map_err(|error| error.error)?;
    Ok(())
}

impl Render for PhotoViewer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor().max(1.);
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
                    .child(div().flex_1().child(self.title.clone()))
                    .when(self.rendered.is_some(), |d| {
                        d.child(
                            button(
                                "photo-zoom",
                                if self.actual_size {
                                    "Fit"
                                } else {
                                    "Actual size"
                                },
                            )
                            .on_click(cx.listener(
                                |viewer, _, _, cx| {
                                    viewer.actual_size = !viewer.actual_size;
                                    cx.notify();
                                },
                            )),
                        )
                    })
                    .when(self.pixels.is_some() && !self.exporting, |d| {
                        d.child(
                            button("photo-export", "Export PNG")
                                .on_click(cx.listener(|viewer, _, _, cx| viewer.export(cx))),
                        )
                    }),
            )
            .child(
                div()
                    .px(px(14.))
                    .pb(px(8.))
                    .text_sm()
                    .text_color(rgb(0xb5becc))
                    .child(self.status),
            )
            .when_some(self.rendered.clone(), |d, rendered| {
                let intrinsic = rendered.size(0);
                if self.actual_size {
                    d.child(
                        div()
                            .id("full-photo-scroll")
                            .min_h_0()
                            .flex_1()
                            .overflow_scroll()
                            .child(
                                img(rendered)
                                    .w(px(intrinsic.width.0 as f32 / scale))
                                    .h(px(intrinsic.height.0 as f32 / scale))
                                    .object_fit(ObjectFit::Contain),
                            ),
                    )
                } else {
                    d.child(
                        div()
                            .min_h_0()
                            .flex_1()
                            .child(img(rendered).size_full().object_fit(ObjectFit::Contain)),
                    )
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a saved Instagram session and a graphical session"]
    fn live_feed_photo_exports_and_reopens() {
        use net::{Event, Net, api::Client};
        use std::{sync::mpsc, time::Duration};
        let (tx, events) = mpsc::channel();
        let net = Net::start(Net::default_profile_dir(), move |event| {
            let _ = tx.send(event);
        });
        let result = (|| {
            let ready = events.recv_timeout(Duration::from_secs(30));
            assert!(
                matches!(ready, Ok(Event::Ready { user_id: Some(_) })),
                "run the probe and close any other Taqueria window first"
            );
            let page = Client::new(net.clone()).feed(None).expect("home feed");
            let photo = page
                .items
                .iter()
                .find_map(|post| post.image.as_ref())
                .expect("feed photo");
            let rgba = decode_photo(&photo.url)
                .expect("full-size CDN photo")
                .into_rgba8();
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("preview.png");
            export_png(&rgba, &path).unwrap();
            assert_eq!(image::open(&path).unwrap().into_rgba8(), rgba);
            rgba.dimensions()
        })();
        net.shutdown();
        let _ = events.recv_timeout(Duration::from_secs(3));
        eprintln!(
            "Live photo exported and re-opened: {}×{}",
            result.0, result.1
        );
    }

    #[test]
    fn export_round_trips_png_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.png");
        let pixels = image::RgbaImage::from_pixel(3, 2, image::Rgba([12, 34, 56, 255]));
        export_png(&pixels, &path).unwrap();
        assert_eq!(image::open(&path).unwrap().into_rgba8(), pixels);
        assert_eq!(
            export_png(&image::RgbaImage::new(1, 1), &path)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(image::open(&path).unwrap().into_rgba8(), pixels);
        let link = dir.path().join("linked.png");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(export_png(&pixels, &link).is_err());
        assert!(link.is_symlink());
    }
}
