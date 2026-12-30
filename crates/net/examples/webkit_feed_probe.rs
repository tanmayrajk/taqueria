//! Opt-in Linux prototype: verify a dedicated browser session and one read-only feed query.

#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    use net::{Event, Net, api::Client};
    use std::{
        sync::mpsc,
        time::{Duration, Instant},
    };

    let args: Vec<_> = std::env::args().skip(1).collect();
    let mode = match args.as_slice() {
        [] => "",
        [flag] if matches!(flag.as_str(), "--check-only" | "--check-discovery" | "--check-bookmark" | "--check-inbox" | "--check-library" | "--check-browse") => flag.as_str(),
        _ => return Err("Usage: webkit_feed_probe [--check-only | --check-discovery | --check-bookmark | --check-inbox | --check-library | --check-browse]".into()),
    };
    let check_only = !mode.is_empty();
    let (send, events) = mpsc::channel();
    let net = Net::start(Net::default_profile_dir(), move |event| {
        let _ = send.send(event);
    });
    let deadline = Instant::now() + Duration::from_secs(if check_only { 45 } else { 300 });
    let result = (|| {
        let mut opened_login = false;
        loop {
            match events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Event::Ready { user_id: Some(_) }) => break,
                Ok(Event::Ready { user_id: None }) if check_only => return Err("No saved Instagram session in the probe profile".into()),
                Ok(Event::Ready { user_id: None }) if !opened_login => {
                    opened_login = true;
                    net.show_login();
                }
                Ok(Event::LoginShown) => eprintln!("Sign in in the Instagram window. Credentials are entered on Instagram only."),
                Ok(Event::LoginClosed) => return Err("Instagram login window was closed".into()),
                Ok(Event::Failed(message)) => return Err(message),
                Err(mpsc::RecvTimeoutError::Timeout) => return Err("Timed out waiting for the Instagram session".into()),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err("WebKitGTK exited before it was ready (check Python GI, GTK 4, and WebKitGTK 6.0)".into()),
                _ => {}
            }
        }
        let client = Client::new(net.clone());
        if mode == "--check-browse" {
            return check_browse(&client);
        }
        if mode == "--check-library" {
            let first = client
                .saved_page(None, None)
                .map_err(|_| "First saved page failed")?;
            println!("Saved query succeeded: {} posts", first.items.len());
            if let Some(cursor) = first.next_cursor.as_deref() {
                let second = client
                    .saved_page(None, Some(cursor))
                    .map_err(|_| "Second saved page failed")?;
                if second.items.is_empty()
                    || second
                        .items
                        .iter()
                        .all(|post| first.items.iter().any(|old| old.pk == post.pk))
                {
                    return Err("Saved pagination returned no new posts".into());
                }
                println!(
                    "Saved pagination succeeded: {} posts on the next page",
                    second.items.len()
                );
            }
            let activity = client.activity().map_err(|_| "Activity request failed")?;
            println!("Activity query succeeded: {} notifications", activity.len());
            let collections = client
                .collections()
                .map_err(|_| "Collections request failed")?;
            println!(
                "Collections query succeeded: {} collections",
                collections.len()
            );
            if let Some((id, _, _)) = collections.first() {
                let page = client
                    .saved_page(Some(id), None)
                    .map_err(|_| "Collection contents request failed")?;
                println!(
                    "Collection contents query succeeded: {} posts",
                    page.items.len()
                );
            }
            return Ok(());
        }
        if mode == "--check-inbox" {
            let page = client.inbox().map_err(|_| "Inbox request failed")?;
            println!("Inbox query succeeded: {} conversations", page.items.len());
            let thread = page
                .items
                .first()
                .ok_or("No conversation available for history check")?;
            let (messages, _) = client
                .messages_page(&thread.id, None)
                .map_err(|_| "Message history request failed")?;
            println!(
                "Read-only history query succeeded: {} messages",
                messages.len()
            );
            return Ok(());
        }
        if mode == "--check-bookmark" {
            return check_bookmark(&client);
        }
        if mode == "--check-discovery" {
            let users = client
                .search_users("instagram")
                .map_err(|_| "People search failed")?;
            println!("People search succeeded: {} results", users.len());
            let account = users
                .into_iter()
                .find(|user| user.username == "instagram")
                .ok_or("Public @instagram account was not returned")?;
            let profile = client
                .profile(&account.pk)
                .map_err(|_| "Public profile request failed")?;
            println!("Public profile query succeeded");
            let page = client
                .user_posts(&profile.username, None)
                .map_err(|_| "Public profile posts request failed")?;
            println!(
                "Public profile posts query succeeded: {} posts",
                page.items.len()
            );
            let post = page
                .items
                .iter()
                .find(|p| p.comment_count > 0)
                .ok_or("No public post with comments was returned")?;
            let comments = client
                .comments(&post.pk)
                .map_err(|_| "Public comments request failed")?;
            println!(
                "Public comments query succeeded: {} comments",
                comments.len()
            );
            return Ok(());
        }
        eprintln!("Instagram session found; requesting the home feed…");
        let page = client.feed(None).map_err(|_| {
            "Instagram did not return a usable home feed; no response contents were printed"
                .to_string()
        })?;
        println!("Home feed query succeeded: {} posts", page.items.len());
        Ok(())
    })();
    net.shutdown();
    let deadline = Instant::now() + Duration::from_secs(3);
    while events
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .is_ok()
    {}
    result
}

#[cfg(target_os = "linux")]
fn check_browse(client: &net::api::Client) -> Result<(), String> {
    let mut failed = Vec::new();
    match client.story_tray() {
        Ok(stories) => {
            println!("Story tray query succeeded: {} stories", stories.len());
            if let Some(story) = stories
                .iter()
                .find(|story| !story.id.is_empty() && story.id.bytes().all(|b| b.is_ascii_digit()))
            {
                match client.story_reel(&story.id) {
                    Ok(frames) if !frames.is_empty() => {
                        println!("Story preview query succeeded: {} frames", frames.len())
                    }
                    _ => failed.push("story frames"),
                }
            }
        }
        Err(_) => failed.push("story tray"),
    }
    for (name, result) in [
        ("Explore", client.explore(None)),
        ("Reels", client.reels(None)),
    ] {
        match result {
            Ok(page) if !page.items.is_empty() => {
                println!("{name} query succeeded: {} posts", page.items.len())
            }
            _ => failed.push(name),
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("Browse checks failed: {}", failed.join(", ")))
    }
}

/// Tests a private bookmark on a public post and always attempts to restore it.
#[cfg(target_os = "linux")]
fn check_bookmark(client: &net::api::Client) -> Result<(), String> {
    fn snapshot(client: &net::api::Client) -> Result<std::collections::HashSet<String>, String> {
        let mut posts = std::collections::HashSet::new();
        let mut cursors = std::collections::HashSet::new();
        let mut after = None;
        for page_index in 0..48 {
            if page_index != 0 {
                std::thread::sleep(std::time::Duration::from_millis(350));
            }
            let page = client.saved_page(None, after.as_deref())?;
            posts.extend(page.items.into_iter().map(|p| p.pk));
            match page.next_cursor {
                None => return Ok(posts),
                Some(next) if cursors.insert(next.clone()) => after = Some(next),
                _ => {
                    return Err(
                        "Bookmark state could not be determined: repeated saved cursor".into(),
                    );
                }
            }
        }
        Err("Bookmark state could not be determined within 48 saved pages".into())
    }

    let before = snapshot(client)?;
    let pk = client
        .user_posts("instagram", None)
        .map_err(|_| "Could not load public test posts")?
        .items
        .into_iter()
        .map(|post| post.pk)
        .find(|pk| !pk.is_empty() && pk.bytes().all(|b| b.is_ascii_digit()) && !before.contains(pk))
        .ok_or("No public test post was confirmed unsaved; no write attempted")?;
    let accepted = client.set_saved(&pk, true);
    let saved = accepted.is_ok()
        && client
            .saved_page(None, None)
            .is_ok_and(|page| page.items.iter().any(|post| post.pk == pk));
    // Don't exit early on an uncertain save: it may have reached Instagram.
    let removed = client.set_saved(&pk, false);
    let restored = if saved && removed.is_ok() {
        client
            .saved_page(None, None)
            .is_ok_and(|page| page.items.iter().all(|post| post.pk != pk))
    } else {
        snapshot(client).is_ok_and(|posts| !posts.contains(&pk))
    };
    if !restored {
        return Err(format!(
            "Could not verify bookmark cleanup for public media {pk}; unsave acknowledged: {}",
            removed.is_ok()
        ));
    }
    println!("Original bookmark state verified restored.");
    if !saved {
        return Err("Instagram did not confirm the live save; original state is unchanged".into());
    }
    println!("Live bookmark save and removal verified.");
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("The WebKitGTK feed probe is Linux-only.");
}
