//! Local tools: image generation installed with one click and given to bots as a skill, played by
//! a fake `uv` and a fake mflux. Nothing is downloaded and nothing of the owner's is touched.
#![cfg(all(target_os = "macos", target_arch = "aarch64"))]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

const REPO: &str = "models--black-forest-labs--FLUX.2-klein-4B";
const ZREPO: &str = "models--Tongyi-MAI--Z-Image-Turbo";

struct Fakes {
    dir: tempfile::TempDir,
}

impl Fakes {
    fn bin(&self) -> PathBuf {
        self.dir.path().join("bin")
    }
    fn hub(&self) -> PathBuf {
        self.dir.path().join("hub")
    }
    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default()
    }
}

fn script(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The fake mflux: downloads the model named by `-m` into `HF_HUB_CACHE` and writes the image it
/// was asked for. One script plays every mflux program.
fn mflux_body(root: &Path) -> String {
    let root = root.display();
    format!(
        r#"if [ -f "{root}/fail" ]; then echo "Downloading 40%" >&2; echo "Error: out of memory" >&2; exit 1; fi
model=""; out=""
while [ $# -gt 0 ]; do [ "$1" = "-m" ] && model="$2"; [ "$1" = "--output" ] && out="$2"; shift; done
case "$model" in
  flux2-klein-4b) repo={REPO}; files="transformer/diffusion_pytorch_model.safetensors text_encoder/model.safetensors.index.json text_encoder/model-00001-of-00002.safetensors text_encoder/model-00002-of-00002.safetensors vae/diffusion_pytorch_model.safetensors tokenizer/tokenizer.json" ;;
  z-image-turbo) repo={ZREPO}; files="transformer/diffusion_pytorch_model.safetensors.index.json transformer/diffusion_pytorch_model-00003-of-00003.safetensors text_encoder/model.safetensors.index.json text_encoder/model-00003-of-00003.safetensors vae/diffusion_pytorch_model.safetensors tokenizer/tokenizer.json" ;;
  *) echo "unknown model $model" >&2; exit 1 ;;
esac
snap="$HF_HUB_CACHE/$repo/snapshots/abc"
mkdir -p "$HF_HUB_CACHE/$repo/blobs"
head -c 1000 /dev/zero > "$HF_HUB_CACHE/$repo/blobs/b1"
for f in $files; do mkdir -p "$(dirname "$snap/$f")"; echo x > "$snap/$f"; done
echo png > "$out"
echo "ran $model $out" >> "{root}/log"
"#
    )
}

fn fakes() -> Fakes {
    let f = Fakes { dir: tempfile::tempdir().unwrap() };
    let root = f.dir.path();
    let bin = f.bin();
    let mflux = mflux_body(root).replace('\'', "'\\''");
    script(
        &root.join("uv"),
        &format!(
            r#"case "$1 $2" in
  "tool dir") echo "{bin}" ;;
  "tool list") [ -f "{bin}/mflux-generate-flux2" ] && echo "mflux v0.19.0" ;;
  "tool install") mkdir -p "{bin}"; for p in mflux-generate-flux2 mflux-generate-flux2-edit mflux-generate-z-image-turbo mflux-generate-qwen; do printf '%s' '#!/bin/sh
{mflux}' > "{bin}/$p"; chmod +x "{bin}/$p"; done; echo "install $3 $4" >> "{root}/log" ;;
  "tool uninstall") rm -f "{bin}"/mflux-*; echo "uninstall $3" >> "{root}/log" ;;
esac
"#,
            bin = bin.display(),
            root = root.display(),
        ),
    );
    f
}

async fn start(home: &Path, f: &Fakes) -> bosund::Handle {
    let (uv, hub) = (f.dir.path().join("uv"), f.hub());
    start_with(home, move |c| {
        c.uv_bin = Some(uv);
        c.hf_hub = Some(hub);
        // Plenty, whatever this machine has.
        c.free_disk = Some(1 << 40);
    })
    .await
}

async fn tool(c: &Client) -> Value {
    c.call("localtool.list", json!({})).await.unwrap()[0].clone()
}

/// Wait until the install is no longer running.
async fn settled(c: &Client) -> Value {
    eventually(|| async {
        let t = tool(c).await;
        (t["job"].is_null() || t["job"]["state"] == "failed").then_some(t)
    })
    .await
}

#[tokio::test]
async fn image_generation_installs_with_one_click_and_goes_to_bots_as_a_skill() {
    let home = tempfile::tempdir().unwrap();
    let f = fakes();
    let h = start(home.path(), &f).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Concept Artist").await;
    let bot_id = bot["id"].as_str().unwrap();

    let t = tool(&c).await;
    assert_eq!(t["id"], "images");
    assert_eq!(t["state"], "missing");
    assert_eq!(t["model"], "FLUX.2 Klein 4B");
    assert_eq!(t["unsupported"], "");
    assert!(c.call("localtool.give", json!({ "id": "images", "bot_id": bot_id, "on": true })).await.is_err());

    c.call("localtool.install", json!({ "id": "images" })).await.unwrap();
    let t = settled(&c).await;
    assert!(t["job"].is_null(), "{t}");
    assert_eq!(t["state"], "ready");
    assert_eq!(t["version"], "0.19.0");
    assert_eq!(t["managed"], true);
    assert!(f.log().contains("install --upgrade mflux"));
    assert!(f.log().contains("first-image.png"), "a first image proved it runs");
    assert!(!home.path().join("tools/images/first-image.png").exists(), "and was cleaned up");

    // A bot gets a skill that calls this machine's program.
    c.call("localtool.give", json!({ "id": "images", "bot_id": bot_id, "on": true })).await.unwrap();
    let skill = c.call("library.get", json!({ "id": "tool:images" })).await.unwrap();
    let text = skill["text"].as_str().unwrap();
    assert_eq!(skill["item"]["bot_ids"], json!([bot_id]));
    assert!(text.contains(&f.bin().join("mflux-generate-flux2").display().to_string()), "{text}");
    assert!(text.contains("-m flux2-klein-4b"));
    assert_eq!(tool(&c).await["bots"], json!([bot_id]));
    c.call("localtool.give", json!({ "id": "images", "bot_id": bot_id, "on": false })).await.unwrap();
    assert_eq!(tool(&c).await["bots"], json!([]));

    // Removing takes it from bots and uninstalls what Bosun installed.
    c.call("localtool.give", json!({ "id": "images", "bot_id": bot_id, "on": true })).await.unwrap();
    c.call("localtool.remove", json!({ "id": "images" })).await.unwrap();
    let t = tool(&c).await;
    assert_eq!(t["state"], "missing");
    assert_eq!(t["bots"], json!([]));
    assert!(f.log().contains("uninstall mflux"));
    assert!(!f.hub().join(REPO).exists());
    h.stop().await;
}

#[tokio::test]
async fn removing_leaves_an_mflux_and_a_model_the_owner_had() {
    let home = tempfile::tempdir().unwrap();
    let f = fakes();
    // The owner installed mflux and the model themselves.
    script(&f.bin().join("mflux-generate-flux2"), &mflux_body(f.dir.path()));
    let snap = f.hub().join(REPO).join("snapshots/abc");
    for file in [
        "transformer/diffusion_pytorch_model.safetensors",
        "text_encoder/model.safetensors.index.json",
        "text_encoder/model-00001-of-00002.safetensors",
        "text_encoder/model-00002-of-00002.safetensors",
        "vae/diffusion_pytorch_model.safetensors",
        "tokenizer/tokenizer.json",
    ] {
        std::fs::create_dir_all(snap.join(file).parent().unwrap()).unwrap();
        std::fs::write(snap.join(file), "x").unwrap();
    }
    let h = start(home.path(), &f).await;
    let c = client(&h).await;
    let t = tool(&c).await;
    assert_eq!(t["state"], "ready");
    assert_eq!(t["managed"], false);

    c.call("localtool.remove", json!({ "id": "images" })).await.unwrap();
    assert!(!f.log().contains("uninstall"));
    assert!(f.bin().join("mflux-generate-flux2").exists());
    assert!(snap.exists());
    h.stop().await;
}

#[tokio::test]
async fn a_failed_install_says_why_and_can_be_dismissed() {
    let home = tempfile::tempdir().unwrap();
    let f = fakes();
    std::fs::write(f.dir.path().join("fail"), "").unwrap();
    let h = start(home.path(), &f).await;
    let c = client(&h).await;

    c.call("localtool.install", json!({ "id": "images" })).await.unwrap();
    let t = settled(&c).await;
    assert_eq!(t["job"]["state"], "failed");
    assert_eq!(t["job"]["error"], "could not make a first image: Error: out of memory");
    assert_eq!(t["state"], "installed", "mflux is there, the model is not");

    c.call("localtool.cancel", json!({ "id": "images" })).await.unwrap();
    assert!(tool(&c).await["job"].is_null());
    assert!(c.call("localtool.install", json!({ "id": "nope" })).await.is_err());
    h.stop().await;
}

#[tokio::test]
async fn a_second_model_downloads_is_picked_for_bots_and_can_be_deleted() {
    let home = tempfile::tempdir().unwrap();
    let f = fakes();
    let h = start(home.path(), &f).await;
    let c = client(&h).await;
    let bot = make_bot(&c, "Painter").await;
    let bot_id = bot["id"].as_str().unwrap();

    let t = tool(&c).await;
    let ids: Vec<&str> = t["models"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["flux2-klein-4b", "z-image-turbo", "qwen-image"]);
    assert!(
        t["models"].as_array().unwrap().iter().all(|m| m["licence"] == "Apache 2.0" && m["ready"] == false)
    );

    c.call("localtool.install", json!({ "id": "images" })).await.unwrap();
    settled(&c).await;
    c.call("localtool.give", json!({ "id": "images", "bot_id": bot_id, "on": true })).await.unwrap();

    // A model that is not downloaded cannot be picked.
    let refused = c.call("localtool.select", json!({ "id": "images", "model": "z-image-turbo" })).await;
    assert!(refused.unwrap_err().to_string().contains("download Z-Image Turbo first"));

    // Downloading it makes it the one bots use, and their skill follows.
    c.call("localtool.install", json!({ "id": "images", "model": "z-image-turbo" })).await.unwrap();
    let t = settled(&c).await;
    assert!(t["job"].is_null(), "{t}");
    assert!(f.log().contains("ran z-image-turbo"));
    let model =
        |t: &Value, id: &str| t["models"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap().clone();
    assert_eq!(model(&t, "z-image-turbo")["ready"], true);
    assert_eq!(model(&t, "z-image-turbo")["selected"], true);
    assert_eq!(model(&t, "z-image-turbo")["managed"], true);
    assert_eq!(t["model"], "Z-Image Turbo");
    let skill = || async {
        c.call("library.get", json!({ "id": "tool:images" })).await.unwrap()["text"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let text = skill().await;
    assert!(text.contains("mflux-generate-z-image-turbo' -m z-image-turbo -q 8 --steps 9"), "{text}");
    assert!(text.contains("makes new images only"));

    // Back to Klein, then delete Z-Image: Klein stays in use.
    c.call("localtool.select", json!({ "id": "images", "model": "flux2-klein-4b" })).await.unwrap();
    assert!(skill().await.contains("-m flux2-klein-4b"));
    c.call("localtool.select", json!({ "id": "images", "model": "z-image-turbo" })).await.unwrap();
    c.call("localtool.model.remove", json!({ "id": "images", "model": "z-image-turbo" })).await.unwrap();
    assert!(!f.hub().join(ZREPO).exists());
    let t = tool(&c).await;
    assert_eq!(model(&t, "z-image-turbo")["ready"], false);
    assert_eq!(model(&t, "flux2-klein-4b")["selected"], true, "another ready model takes over");
    assert!(skill().await.contains("-m flux2-klein-4b"));
    assert_eq!(t["state"], "ready");

    // A model the owner downloaded themselves is never deleted.
    let theirs = f.hub().join("models--Qwen--Qwen-Image-2512");
    std::fs::create_dir_all(&theirs).unwrap();
    assert!(
        c.call("localtool.model.remove", json!({ "id": "images", "model": "qwen-image" })).await.is_err()
    );
    assert!(theirs.exists());
    h.stop().await;
}
