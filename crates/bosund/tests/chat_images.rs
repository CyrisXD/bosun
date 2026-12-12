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

/// A one-file HTTP server on localhost. Returns its port.
async fn serve(body: &'static [u8]) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = listener.accept().await {
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf).await;
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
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
    for want in ["http on localhost", "outside your folder", "not a PNG"] {
        assert!(text.contains(want), "{want:?} missing from {text}");
    }
    h.stop().await;
}
