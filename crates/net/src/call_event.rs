//! Parse call and ring events from either platform's Instagram web host.

use crate::CallEvent;

/// A `{type:"call", …}` message from call.js or realtime.js.
pub(crate) fn call_event(v: &serde_json::Value) -> Option<CallEvent> {
    if let Some(caller) = v["ringing"].as_str() {
        return Some(CallEvent::Ringing {
            caller: caller.to_owned(),
            video: v["video"].as_bool() == Some(true),
        });
    }
    // Frame-rate diagnostics from call.js (per second: frames from the track, frames sent, ms per JPEG).
    if v["fps"].is_object() {
        let f = &v["fps"];
        eprintln!(
            "[call] page fps  me got {} sent {} ({} ms, {})  them got {} sent {} ({} ms, {})",
            f["me"]["got"],
            f["me"]["sent"],
            f["me"]["ms"],
            f["me"]["size"],
            f["them"]["got"],
            f["them"]["sent"],
            f["them"]["ms"],
            f["them"]["size"]
        );
        return None;
    }
    if v["ringEnded"].as_bool() == Some(true) {
        return Some(CallEvent::RingEnded);
    }
    if let Some(s) = v["state"].as_str() {
        return Some(CallEvent::State(s.to_owned()));
    }
    if let Some(m) = v["muted"].as_bool() {
        return Some(CallEvent::Muted(m));
    }
    let peer = || v["peer"].as_str().unwrap_or_default().to_owned();
    if let Some(f) = v["frame"].as_str() {
        return crate::base64_decode(f).map(|jpeg| CallEvent::Frame {
            me: v["me"].as_bool() == Some(true),
            peer: peer(),
            jpeg,
        });
    }
    if let Some(on) = v["video"].as_bool() {
        return Some(CallEvent::Video { peer: peer(), on });
    }
    if let Some(list) = v["devices"].as_array() {
        let s = |d: &serde_json::Value, k: &str| d[k].as_str().unwrap_or_default().to_owned();
        return Some(CallEvent::Devices(
            list.iter()
                .map(|d| (s(d, "kind"), s(d, "id"), s(d, "label")))
                .collect(),
        ));
    }
    if let Some(on) = v["sharing"].as_bool() {
        return Some(CallEvent::Sharing {
            on,
            error: v["shareError"].as_str().map(str::to_owned),
        });
    }
    if let Some(list) = v["peers"].as_array() {
        return Some(CallEvent::Peers(
            list.iter()
                .filter_map(|p| {
                    Some((
                        p["id"].as_str()?.to_owned(),
                        p["name"].as_str().unwrap_or_default().to_owned(),
                    ))
                })
                .collect(),
        ));
    }
    let c = &v["camera"];
    if c.is_object() {
        return Some(CallEvent::Camera {
            available: c["available"].as_bool() == Some(true),
            on: c["on"].as_bool() == Some(true),
        });
    }
    let s = &v["speaking"];
    s.is_object().then(|| CallEvent::Speaking {
        me: s["me"].as_bool() == Some(true),
        peers: s["peers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p.as_str().map(str::to_owned))
            .collect(),
    })
}
