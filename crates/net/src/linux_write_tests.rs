//! Write contract tests using fake Instagram replies. No browser or account is used.

use std::sync::mpsc;

use serde_json::{Value, json};

use crate::{
    Command, Method, Net, Response,
    api::{COMMENT, Client, LIKE, SAVE, SEND_TEXT, UNLIKE, UNSAVE},
};

#[test]
fn saved_pages_use_the_cursor_and_reject_uncertain_endings() {
    let (tx, rx) = mpsc::channel();
    let server = std::thread::spawn(move || {
        for (expected_path, response) in [
            (
                "/api/v1/feed/saved/posts/",
                json!({"items": [{"media":{"id":"123_42","pk":"123"}}], "more_available":true, "next_max_id":"a&b"}),
            ),
            (
                "/api/v1/feed/saved/posts/?max_id=a%26b",
                json!({"items": [], "more_available":false}),
            ),
            ("/api/v1/feed/saved/posts/", json!({"items": []})),
        ] {
            let Command::Request {
                method: Method::Get,
                path,
                reply,
                ..
            } = rx.recv().unwrap()
            else {
                panic!("expected saved request")
            };
            assert_eq!(path, expected_path);
            reply
                .send(Ok(Response {
                    status: 200,
                    body: response.to_string(),
                }))
                .unwrap();
        }
    });
    let client = Client::new(Net { tx, thread_id: 0 });
    let first = client.saved_page(None, None).unwrap();
    assert_eq!(first.items[0].pk, "123");
    assert_eq!(first.next_cursor.as_deref(), Some("a&b"));
    assert!(
        client
            .saved_page(None, first.next_cursor.as_deref())
            .unwrap()
            .next_cursor
            .is_none()
    );
    assert!(client.saved_page(None, None).is_err());
    server.join().unwrap();
}

#[test]
fn actions_send_expected_payloads_and_require_confirmation() {
    let (tx, rx) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let page = r#"["DTSGInitialData",[],{"token":"test-token"},1]["LSD",[],{"token":"test-lsd"},2]{"NON_FACEBOOK_USER_ID":"42"}"#;
        let cases = [
            (
                LIKE.0,
                "/input/media_id",
                "123",
                "xig_media_like",
                json!({"ok": true}),
            ),
            (
                UNLIKE.0,
                "/input/media_id",
                "123",
                "xig_media_unlike",
                json!({"ok": true}),
            ),
            (
                SAVE.0,
                "/input/media_id",
                "123",
                "xig_media_save",
                json!({"ok": true}),
            ),
            (
                UNSAVE.0,
                "/input/media_id",
                "123",
                "xig_media_unsave",
                json!({"ok": true}),
            ),
            (
                SEND_TEXT.0,
                "/ig_thread_igid",
                "456",
                "xig_direct_text_send_with_slide_messaging_response",
                json!({"message_id":"789"}),
            ),
            (
                COMMENT.0,
                "/data/media_id",
                "123",
                "xig_comment_create",
                json!({"comment":{"pk":"789","text":"Hello & good night"}}),
            ),
            (
                SEND_TEXT.0,
                "/ig_thread_igid",
                "456",
                "xig_direct_text_send_with_slide_messaging_response",
                Value::Null,
            ),
            (
                COMMENT.0,
                "/data/media_id",
                "123",
                "xig_comment_create",
                Value::Null,
            ),
        ];
        let Command::Request {
            method: Method::Get,
            path,
            reply,
            ..
        } = rx.recv().unwrap()
        else {
            panic!("expected session bootstrap")
        };
        assert_eq!(path, "/");
        reply
            .send(Ok(Response {
                status: 200,
                body: page.into(),
            }))
            .unwrap();
        for (name, target, id, root, data) in cases {
            let Command::Request {
                method: Method::Post,
                body: Some(body),
                headers,
                reply,
                ..
            } = rx.recv().unwrap()
            else {
                panic!("expected GraphQL write")
            };
            assert!(
                headers
                    .iter()
                    .any(|(k, v)| k == "x-fb-friendly-name" && v == name)
            );
            let encoded = url::form_urlencoded::parse(body.as_bytes())
                .find(|(k, _)| k == "variables")
                .unwrap()
                .1;
            let variables: Value = serde_json::from_str(&encoded).unwrap();
            assert_eq!(variables.pointer(target).and_then(Value::as_str), Some(id));
            if name == COMMENT.0 {
                assert_eq!(variables["data"]["comment_text"], "Hello & good night");
            } else if name == SEND_TEXT.0 {
                assert_eq!(
                    variables["text"]["sensitive_string_value"],
                    "Hello & good night"
                );
                assert!(
                    variables["offline_threading_id"]
                        .as_str()
                        .is_some_and(|id| id.parse::<u64>().is_ok())
                );
            }
            reply
                .send(Ok(Response {
                    status: 200,
                    body: json!({"data": { (root): data }}).to_string(),
                }))
                .unwrap();
        }
    });
    let client = Client::new(Net { tx, thread_id: 0 });
    client.set_like("123", true).unwrap();
    client.set_like("123", false).unwrap();
    client.set_saved("123", true).unwrap();
    client.set_saved("123", false).unwrap();
    assert_eq!(
        client.send_text("456", "Hello & good night").unwrap(),
        "789"
    );
    assert_eq!(
        client
            .add_comment("123", "Hello & good night", None)
            .unwrap()
            .id,
        "789"
    );
    assert!(client.send_text("456", "Hello & good night").is_err());
    assert!(
        client
            .add_comment("123", "Hello & good night", None)
            .is_err()
    );
    server.join().unwrap();
}
