//! M9 checks: two daemons on different ports and homes each keep their own bots and chats; a
//! pairing link from one opens it and nothing else; a wrong token is refused.

mod common;

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

fn names(bots: &Value) -> Vec<&str> {
    bots.as_array().into_iter().flatten().filter_map(|b| b["name"].as_str()).collect()
}

#[tokio::test]
async fn two_daemons_keep_their_own_bots_and_both_chat() {
    let (home_a, home_b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let a = start_with(home_a.path(), |c| c.host_name = Some("Studio".into())).await;
    let b = start_with(home_b.path(), |c| c.host_name = Some("Mini".into())).await;
    assert_ne!(a.addr.port(), b.addr.port());
    let (ca, cb) = (client(&a).await, client(&b).await);

    let (ia, ib) =
        (ca.call("host.info", Value::Null).await.unwrap(), cb.call("host.info", Value::Null).await.unwrap());
    assert_eq!((ia["name"].as_str(), ib["name"].as_str()), (Some("Studio"), Some("Mini")));
    assert_ne!(ia["id"], ib["id"]);

    let on_a = make_bot(&ca, "Ada").await;
    let on_b = make_bot(&cb, "Brook").await;
    assert_eq!(names(&ca.call("bot.list", Value::Null).await.unwrap()), ["Ada"]);
    assert_eq!(names(&cb.call("bot.list", Value::Null).await.unwrap()), ["Brook"]);

    // Each message goes to the daemon it was sent to, and only there.
    let ra = say(&ca, on_a["chat_id"].as_str().unwrap(), "[[say:from the studio]]").await;
    let rb = say(&cb, on_b["chat_id"].as_str().unwrap(), "[[say:from the mini]]").await;
    assert!(text_of(&ra).contains("from the studio"), "{ra}");
    assert!(text_of(&rb).contains("from the mini"), "{rb}");
    let err = ca.call("chat.messages", json!({ "chat_id": on_b["chat_id"] })).await;
    assert!(err.is_err() || err.unwrap().as_array().is_some_and(Vec::is_empty));

    a.stop().await;
    b.stop().await;
}

#[tokio::test]
async fn a_pairing_link_opens_its_host_and_a_wrong_token_is_refused() {
    let (home_a, home_b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let a = start(home_a.path()).await;
    let b = start(home_b.path()).await;
    let cb = client(&b).await;

    // The default link for a loopback daemon points at loopback and says so. Since M15 it holds
    // a one-time code, never the host's own token.
    let r = cb.call("host.pair_link", Value::Null).await.unwrap();
    assert_eq!(r["loopback_only"], true);
    let link = r["link"].as_str().unwrap();
    assert!(link.starts_with(&format!("bosun://pair/127.0.0.1:{}?code=", b.addr.port())), "{link}");
    assert!(!link.contains(b.token()));
    let (url, code) = bosun_proto::parse_pair_link(link).expect("a pairing link");
    let (paired, _token) = Client::pair(&url, &code, "Studio").await.expect("the link works");
    assert_eq!(
        paired.call("host.info", Value::Null).await.unwrap()["id"],
        cb.call("host.info", Value::Null).await.unwrap()["id"]
    );

    // A given address is used as is; the port is added when missing.
    let r = cb.call("host.pair_link", json!({ "address": "mini.tail1234.ts.net" })).await.unwrap();
    let link = r["link"].as_str().unwrap();
    assert!(
        link.starts_with(&format!("bosun://pair/mini.tail1234.ts.net:{}?code=", b.addr.port())),
        "{link}"
    );
    let r = cb.call("host.pair_link", json!({ "address": "100.64.0.7:9000" })).await.unwrap();
    assert!(r["link"].as_str().unwrap().starts_with("bosun://pair/100.64.0.7:9000?code="));
    assert!(cb.call("host.pair_link", json!({ "address": "not a host/" })).await.is_err());

    // Host A's token does not open host B, and a code host B never gave out is refused.
    let err = Client::connect(&b.url(), a.token()).await.err().expect("refused");
    assert_eq!(err.code, bosun_proto::codes::UNAUTHORIZED as i64);
    let forged = bosun_proto::pair_link(&format!("127.0.0.1:{}", b.addr.port()), a.token());
    let (url, code) = bosun_proto::parse_pair_link(&forged).unwrap();
    let err = Client::pair(&url, &code, "Forged").await.err().expect("refused");
    assert_eq!(err.code, bosun_proto::codes::UNAUTHORIZED as i64);

    a.stop().await;
    b.stop().await;
}
