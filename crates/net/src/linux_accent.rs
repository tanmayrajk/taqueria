//! Follow desktop appearance through the freedesktop Settings portal when available.
use std::{
    sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    time::Duration,
};

use ashpd::desktop::{
    Color,
    settings::{ColorScheme, ReducedMotion, Settings},
};
use smol::{future::race, stream::StreamExt as _};

const UNKNOWN: u32 = u32::MAX;
const NAMESPACE: &str = "org.freedesktop.appearance";
static COLOR: AtomicU32 = AtomicU32::new(UNKNOWN);
static DARK: AtomicBool = AtomicBool::new(true);
static REDUCED: AtomicBool = AtomicBool::new(false);

pub fn windows_accent() -> Option<u32> {
    let value = COLOR.load(Relaxed);
    (value != UNKNOWN).then_some(value)
}

pub fn system_dark() -> bool {
    DARK.load(Relaxed)
}
pub fn reduced_motion() -> bool {
    REDUCED.load(Relaxed)
}

fn rgb(color: Color) -> Option<u32> {
    let components = [color.red(), color.green(), color.blue()];
    components.into_iter().try_fold(0, |rgb, component| {
        (component.is_finite() && (0.0..=1.0).contains(&component))
            .then(|| rgb << 8 | (component * 255.0).round() as u32)
    })
}

pub fn watch(changed: impl Fn() + Send + 'static) {
    let _ = std::thread::Builder::new()
        .name("taqueria-appearance".into())
        .spawn(move || {
            smol::block_on(async move {
                let Some(portal) = race(async { Settings::new().await.ok() }, async {
                    smol::Timer::after(Duration::from_secs(3)).await;
                    None
                })
                .await
                else {
                    return;
                };
                let Ok(mut updates) = portal.receive_setting_changed().await else {
                    return;
                };
                if let Ok(scheme) = portal.color_scheme().await {
                    DARK.store(scheme != ColorScheme::PreferLight, Relaxed);
                }
                if let Ok(color) = portal.accent_color().await {
                    COLOR.store(rgb(color).unwrap_or(UNKNOWN), Relaxed);
                }
                if let Ok(motion) = portal.reduced_motion().await {
                    REDUCED.store(motion == ReducedMotion::ReducedMotion, Relaxed);
                }
                changed();
                while let Some(setting) = updates.next().await {
                    if setting.namespace() != NAMESPACE {
                        continue;
                    }
                    match setting.key() {
                        "color-scheme" => {
                            if let Ok(scheme) = portal.color_scheme().await {
                                DARK.store(scheme != ColorScheme::PreferLight, Relaxed);
                            }
                        }
                        "accent-color" => {
                            COLOR.store(
                                portal
                                    .accent_color()
                                    .await
                                    .ok()
                                    .and_then(rgb)
                                    .unwrap_or(UNKNOWN),
                                Relaxed,
                            );
                        }
                        "reduced-motion" => {
                            if let Ok(motion) = portal.reduced_motion().await {
                                REDUCED.store(motion == ReducedMotion::ReducedMotion, Relaxed);
                            }
                        }
                        _ => continue,
                    }
                    changed();
                }
            });
        });
}

#[test]
fn normalized_accent_is_rgb() {
    assert_eq!(rgb(Color::new(1.0, 0.5, 0.0)), Some(0xff8000));
}
