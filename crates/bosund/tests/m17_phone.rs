//! M17 checks for what the phone app needs from a host beyond the desktop's calls: the list of
//! cards that wait for the owner, and sending a file (a photo) to attach to a message.

mod common;

use base64::Engine;
use common::*;
use serde_json::{Value, json};

#[tokio::test]
async fn waiting_cards_are_listed_with_their_block_until_answered() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();
    assert_eq!(c.call("card.pending", Value::Null).await.unwrap(), json!([]));

    let ask = json!({ "question": "Ship it?", "options": ["Yes", "No"] });
    let done = say(&c, chat, &format!("check [[do:card_ask {ask}]]")).await;
    let card = block(&done, "decision").unwrap();

    let pending = c.call("card.pending", Value::Null).await.unwrap();
    let list = pending.as_array().unwrap();
    assert_eq!(list.len(), 1, "{pending}");
    let p = &list[0];
    assert_eq!(
        (p["card_id"].clone(), p["kind"].as_str(), p["chat_id"].as_str(), p["bot_id"].clone()),
        (card["card_id"].clone(), Some("decision"), Some(chat), bot["id"].clone())
    );
    assert_eq!(p["message_id"], done["id"]);
    assert_eq!(p["block"]["type"], "decision");
    assert_eq!(p["block"]["question"], "Ship it?");
    assert_eq!(p["block"]["options"], json!(["Yes", "No"]));

    // Answering it takes it off the list, and clients are told the list changed.
    c.call("card.answer", json!({ "card_id": card["card_id"], "answer": "Yes" })).await.unwrap();
    assert!(wait_changed(&c, "cards").await);
    wait_done(&c, chat).await;
    assert_eq!(c.call("card.pending", Value::Null).await.unwrap(), json!([]));
}

#[tokio::test]
async fn a_sent_file_is_kept_on_the_host_and_attaches_to_a_message() {
    let home = tempfile::tempdir().unwrap();
    let h = start(home.path()).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Deck").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);

    // The name cannot leave the uploads folder.
    let up = c
        .call("file.upload", json!({ "name": "../../photo 1.jpg", "data": b64(b"not really a jpeg") }))
        .await
        .unwrap();
    assert_eq!(up["name"], "photo 1.jpg");
    let path = std::path::PathBuf::from(up["path"].as_str().unwrap());
    assert!(path.starts_with(home.path().join("uploads")), "{path:?}");
    assert_eq!(std::fs::read(&path).unwrap(), b"not really a jpeg");

    // It attaches like a file picked on the host.
    let done = say(&c, chat, "look at this").await;
    assert_eq!(done["status"], "done");
    c.call("chat.send", json!({ "chat_id": chat, "text": "and this", "attachments": [up] })).await.unwrap();
    wait_done(&c, chat).await;
    let msgs = c.call("chat.messages", json!({ "chat_id": chat })).await.unwrap();
    let sent = msgs.as_array().unwrap().iter().rev().find(|m| m["role"] == "user").unwrap();
    assert_eq!(block(sent, "attachment").unwrap()["name"], "photo 1.jpg");

    // Refused: not base64, empty, too large.
    for (data, why) in
        [("%%%".to_string(), "base64"), (String::new(), "empty"), ("A".repeat(12 * 1024 * 1024), "too large")]
    {
        let err = c.call("file.upload", json!({ "name": "x.bin", "data": data })).await.unwrap_err();
        assert!(err.message.contains(why), "{}", err.message);
    }
}
