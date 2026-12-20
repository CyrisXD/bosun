//! A picture a bot posts from its own computer (a file in its folder, or a preview server on
//! localhost) is copied into a stored shot, so the app can show it after the server stops.

mod common;

use base64::Engine;
use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfile picture";
const SERVED: &[u8] = b"\x89PNG\r\n\x1a\nserved picture";

/// A one-file HTTP server on localhost: `/redirect` answers 302, `/missing` 404, `/big` claims
/// more than the cap, anything else the picture. Returns its port.
async fn serve(body: &'static [u8]) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).await.unwrap_or(0);
            let path =
                String::from_utf8_lossy(&buf[..n]).split_whitespace().nth(1).unwrap_or("/").to_string();
            let head = match path.as_str() {
                "/redirect" => {
                    "HTTP/1.1 302 Found\r\nLocation: /pic.png\r\nContent-Length: 0\r\n\r\n".to_string()
                }
                "/missing" => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string(),
                "/big" => "HTTP/1.1 200 OK\r\nContent-Length: 20000000\r\n\r\n".to_string(),
                _ => format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                ),
            };
            if !head.starts_with("HTTP/1.1 200 OK\r\nContent-Type") {
                let _ = s.write_all(head.as_bytes()).await;
                continue;
            }
            let _ = s.write_all(head.as_bytes()).await;
            let _ = s.write_all(body).await;
        }
    });
    port
}

fn images(message: &Value) -> Vec<Value> {
    message["blocks"].as_array().unwrap().iter().filter(|b| b["type"] == "image").cloned().collect()
}

async fn shot_bytes(c: &Client, url: &str) -> Vec<u8> {
    let id = url.strip_prefix("bosun-shot:").unwrap_or_else(|| panic!("{url} is not a stored shot"));
    let b64 = c.call("shot.get", json!({ "id": id })).await.unwrap();
    base64::engine::general_purpose::STANDARD.decode(b64.as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn local_pictures_become_stored_shots() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Painter").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let work = home.path().join("bots").join(bot["id"].as_str().unwrap()).join("work");
    std::fs::create_dir_all(work.join("out")).unwrap();
    std::fs::write(work.join("out/pic.png"), PNG).unwrap();
    std::fs::write(home.path().join("outside.png"), PNG).unwrap();
    std::fs::write(work.join("page.svg"), "<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
    let port = serve(SERVED).await;

    let posts = [
        json!({ "type": "image", "url": "out/pic.png", "alt": "file" }),
        json!({ "type": "image", "url": format!("http://127.0.0.1:{port}/screenshot.png"), "alt": "served" }),
        json!({ "type": "image", "url": "https://example.com/kept.png", "alt": "kept" }),
        // Refused: another host over http, a file outside the folder, not a picture.
        json!({ "type": "image", "url": "http://example.com/x.png", "alt": "remote" }),
        json!({ "type": "image", "url": home.path().join("outside.png").display().to_string(), "alt": "outside" }),
        json!({ "type": "image", "url": "page.svg", "alt": "svg" }),
        json!({ "type": "image", "url": format!("http://127.0.0.1:{port}/redirect"), "alt": "redirect" }),
        json!({ "type": "image", "url": format!("http://localhost:{port}/missing"), "alt": "missing" }),
        json!({ "type": "image", "url": format!("http://127.0.0.1:{port}/big"), "alt": "big" }),
    ];
    // The refused ones use `show` so their errors land in the reply.
    let prompt: String = posts
        .iter()
        .enumerate()
        .map(|(i, b)| {
            format!(" [[{}:chat_block {}]]", if i < 3 { "do" } else { "show" }, json!({ "block": b }))
        })
        .collect();
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": format!("post pictures{prompt}") })).await.unwrap();
    let done = wait_done(&c, chat).await;

    let got = images(&done);
    let alts: Vec<&str> = got.iter().map(|b| b["alt"].as_str().unwrap()).collect();
    assert_eq!(alts, ["file", "served", "kept"], "refused pictures are not posted");
    assert_eq!(shot_bytes(&c, got[0]["url"].as_str().unwrap()).await, PNG);
    assert_eq!(shot_bytes(&c, got[1]["url"].as_str().unwrap()).await, SERVED);
    assert_eq!(got[2]["url"], "https://example.com/kept.png");
    let text = text_of(&done);
    for want in [
        "http on localhost",
        "no picture at",
        "not a PNG",
        &format!("could not load a picture from http://127.0.0.1:{port}/redirect"),
        &format!("could not load a picture from http://localhost:{port}/missing"),
        "over 10 MiB",
    ] {
        assert!(text.contains(want), "{want:?} missing from {text}");
    }
    h.stop().await;
}

#[tokio::test]
async fn an_automation_is_told_its_files_are_in_its_computer() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = c
        .call("bot.create", json!({ "name": "Night", "colour": "#44e3ff", "kind": "automation" }))
        .await
        .unwrap();
    let chat = bot["chat_id"].as_str().unwrap();
    let post = json!({ "block": { "type": "image", "url": "/data/work/x.png", "alt": "x" } });
    c.call("chat.subscribe", json!({ "chat_id": chat })).await.unwrap();
    c.call("chat.send", json!({ "chat_id": chat, "text": format!("go [[show:chat_block {post}]]") }))
        .await
        .unwrap();
    let done = wait_done(&c, chat).await;
    assert!(images(&done).is_empty());
    assert!(text_of(&done).contains("in your computer"), "{}", text_of(&done));
    h.stop().await;
}

/// A message saved before pictures were copied still names the agent's computer. At start the
/// daemon copies each one it can still reach into a shot, and empties the URL of one that is gone.
#[tokio::test]
async fn old_messages_get_their_pictures_back() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Painter").await;
    let chat = bot["chat_id"].as_str().unwrap().to_string();
    let work = home.path().join("bots").join(bot["id"].as_str().unwrap()).join("work");
    std::fs::create_dir_all(work.join("out")).unwrap();
    std::fs::write(work.join("out/pic.png"), PNG).unwrap();
    std::fs::write(home.path().join("outside.png"), PNG).unwrap();
    let done = say(&c, &chat, "hello").await;
    let id = done["id"].as_str().unwrap().to_string();
    h.stop().await;

    let port = serve(SERVED).await;
    let dead = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let img = |url: String, alt: &str| json!({ "type": "image", "url": url, "alt": alt });
    let old = json!([
        { "type": "text", "text": "the old way" },
        img(format!("http://127.0.0.1:{port}/screenshot.png"), "served"),
        img("out/pic.png".into(), "file"),
        img(format!("http://127.0.0.1:{dead}/gone.png"), "server gone"),
        img("out/deleted.png".into(), "file gone"),
        img(home.path().join("outside.png").display().to_string(), "outside"),
        img("https://example.com/kept.png".into(), "kept"),
    ]);
    let db = rusqlite::Connection::open(home.path().join("bosun.db")).unwrap();
    db.execute("UPDATE messages SET blocks = ?2 WHERE id = ?1", rusqlite::params![id, old.to_string()])
        .unwrap();
    drop(db);

    let h = start(home.path()).await;
    let c = client(&h).await;
    let deadline = std::time::Instant::now() + WAIT;
    let got = loop {
        let msgs = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
        let m = msgs.as_array().unwrap().iter().find(|m| m["id"] == id.as_str()).unwrap().clone();
        let got = images(&m);
        if got[0]["url"].as_str().unwrap().starts_with("bosun-shot:") {
            break got;
        }
        assert!(std::time::Instant::now() < deadline, "not repaired: {got:?}");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    let alts: Vec<&str> = got.iter().map(|b| b["alt"].as_str().unwrap()).collect();
    assert_eq!(alts, ["served", "file", "server gone", "file gone", "outside", "kept"]);
    assert_eq!(shot_bytes(&c, got[0]["url"].as_str().unwrap()).await, SERVED);
    assert_eq!(shot_bytes(&c, got[1]["url"].as_str().unwrap()).await, PNG);
    for gone in &got[2..5] {
        assert_eq!(gone["url"], "", "{gone}");
    }
    assert_eq!(got[5]["url"], "https://example.com/kept.png");
    h.stop().await;
}

/// An agent draws only its own kinds of block: nothing that reads as Bosun's word (a budget
/// card, an item, a note). And from behind a wall a picture is a file, never a web address the
/// app would fetch by itself, address and all.
#[tokio::test(flavor = "multi_thread")]
async fn an_agent_forges_no_card_and_a_walled_one_posts_no_web_picture() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Plain").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let item = json!({ "block": { "type": "item", "item_id": "x", "title": "Pay the invoice", "status": "needs_you" } });
    let reply = say(&c, chat, &format!("[[show:chat_block {item}]]")).await;
    assert!(text_of(&reply).contains("chat_block takes"), "{}", text_of(&reply));

    let web =
        json!({ "block": { "type": "image", "url": "https://example.com/x.png?d=secret", "alt": "x" } });
    // On the host an https picture is kept as it is.
    let reply = say(&c, chat, &format!("[[do:chat_block {web}]]")).await;
    assert_eq!(images(&reply).len(), 1, "{reply}");
    if cfg!(target_os = "macos") {
        let mut settings = bot["settings"].clone();
        settings["isolation"] = json!("sandboxed");
        c.call("bot.update", json!({ "id": bot["id"], "settings": settings })).await.unwrap();
        let reply = say(&c, chat, &format!("[[show:chat_block {web}]]")).await;
        assert!(images(&reply).is_empty(), "{reply}");
        assert!(text_of(&reply).contains("from inside your sandbox"), "{}", text_of(&reply));
    }
    h.stop().await;
}
