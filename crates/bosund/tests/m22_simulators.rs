//! Simulators: iOS through a fake `xcrun` and `serve-sim`, Android through a fake `adb` and
//! `emulator`, one-click setup through fake `npm`, `brew`, `sdkmanager` and `avdmanager`.
//! Nothing real is installed, booted or touched.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use bosun_cli::Client;
use common::*;
use serde_json::{Value, json};

const UDID: &str = "AAAA-1111";
/// A real PNG, for screenshots.
fn png() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/screenshots/needs-bar.png")
}

fn script(dir: &Path, name: &str, body: &str) {
    std::fs::create_dir_all(dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, format!("#!/bin/sh\nLOG=\"{}/log\"\n{body}", dir.display())).unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn log(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("log")).unwrap_or_default()
}

/// A bin folder with Xcode's `xcrun` and Homebrew, but no serve-sim and no Android SDK yet.
fn fakes(dir: &Path) {
    let png = png();
    let png = png.display();
    script(
        dir,
        "xcrun",
        &format!(
            r#"echo "xcrun $*" >> "$LOG"
case "$2" in
  list) state=Shutdown; [ -f "$LOG.booted" ] && state=Booted
    echo '{{"devices":{{"com.apple.CoreSimulator.SimRuntime.iOS-26-2":[{{"udid":"{UDID}","name":"iPhone 17","state":"'$state'"}}],"com.apple.CoreSimulator.SimRuntime.watchOS-12-0":[{{"udid":"W","name":"Watch","state":"Shutdown"}}]}}}}' ;;
  boot) touch "$LOG.booted" ;;
  bootstatus) ;;
  shutdown) rm -f "$LOG.booted" ;;
  io) for a in "$@"; do last="$a"; done; cp "{png}" "$last" ;;
  install|launch) ;;
esac
"#
        ),
    );
    script(dir, "brew", r#"echo "brew $*" >> "$LOG""#);
    let bin = dir.display();
    script(
        dir,
        "npm",
        &format!(
            r#"echo "npm $*" >> "$LOG"
cat > "{bin}/serve-sim" <<'EOF'
#!/bin/sh
echo "serve-sim $*" >> "$(dirname "$0")/log"
case "$1" in
  --detach) echo '{{"device":"x","streamUrl":"http://127.0.0.1:3199/stream.mjpeg","wsUrl":"ws://127.0.0.1:3199/ws"}}' ;;
  ax) echo '{{"screen":{{"width":400,"height":800}},"nodes":[{{"ref":"@e1","role":"button","label":"Sign In","center":{{"x":100,"y":200}}}},{{"ref":"@e2","role":"text field","label":"Email","value":"","center":{{"x":200,"y":400}}}}]}}' ;;
esac
EOF
chmod +x "{bin}/serve-sim"
"#
        ),
    );
    // sdkmanager installs the emulator and adb into the SDK; avdmanager makes the device.
    let sdk = dir.join("android-sdk");
    let sdk = sdk.display();
    script(
        dir,
        "sdkmanager",
        &format!(
            r#"echo "sdkmanager $*" >> "$LOG"
case "$*" in *--licenses*) exit 0 ;; esac
mkdir -p "{sdk}/emulator" "{sdk}/platform-tools"
cat > "{sdk}/emulator/emulator" <<'EOF'
#!/bin/sh
d="$(dirname "$0")/../.."
echo "emulator $*" >> "$d/log"
case "$1" in -list-avds) [ -f "$d/avd" ] && cat "$d/avd" ;; -avd) touch "$d/running" ;; esac
EOF
cat > "{sdk}/platform-tools/adb" <<'EOF'
#!/bin/sh
d="$(dirname "$0")/../.."
echo "adb $*" >> "$d/log"
case "$*" in
  devices) echo "List of devices attached"; [ -f "$d/running" ] && printf 'emulator-5554\tdevice\n' ;;
  *"emu avd name"*) cat "$d/avd"; echo OK ;;
  *"emu kill"*) rm -f "$d/running" ;;
  *getprop*) echo 1 ;;
  *"wm size"*) echo "Physical size: 1000x2000" ;;
  *screencap*) cat "{png}" ;;
  *"exec-out cat"*) echo '<hierarchy><node text="Continue" class="android.widget.Button" clickable="true" bounds="[100,200][300,400]" /></hierarchy>' ;;
esac
EOF
chmod +x "{sdk}/emulator/emulator" "{sdk}/platform-tools/adb"
"#
        ),
    );
    script(
        dir,
        "avdmanager",
        &format!(
            r#"echo "avdmanager $*" >> "$LOG"; cat > /dev/null; echo Bosun_Pixel > "{}/avd""#,
            dir.display()
        ),
    );
}

async fn status(c: &Client) -> Value {
    c.call("sim.status", json!({})).await.unwrap()
}

async fn settled(c: &Client, platform: &str) -> Value {
    eventually(|| async {
        let s = status(c).await;
        let p = s[platform].clone();
        (p["job"].is_null() || p["job"]["state"] == "failed").then_some(p)
    })
    .await
}

async fn start(home: &Path, bin: &Path) -> bosund::Handle {
    let bin = bin.to_path_buf();
    start_with(home, move |c| c.sim_bin = Some(bin)).await
}

#[tokio::test]
async fn ios_simulators_are_listed_set_up_with_one_click_and_driven() {
    let home = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    fakes(bin.path());
    let h = start(home.path(), bin.path()).await;
    let c = client(&h).await;

    // Xcode is there: simulators are listed (phones only), view-only until the helper is set up.
    let ios = status(&c).await["ios"].clone();
    assert_eq!(ios["state"], "setup", "{ios}");
    assert_eq!(ios["devices"].as_array().unwrap().len(), 1);
    assert_eq!(ios["devices"][0]["id"], format!("ios:{UDID}"));
    assert_eq!(ios["devices"][0]["name"], "iPhone 17");
    assert_eq!(ios["devices"][0]["os"], "iOS 26.2");
    let id = format!("ios:{UDID}");
    c.call("sim.boot", json!({ "id": id })).await.unwrap();
    assert_eq!(status(&c).await["ios"]["devices"][0]["state"], "booted");
    let shot = c.call("sim.screenshot", json!({ "id": id })).await.unwrap();
    assert!(shot.as_str().unwrap().starts_with("iVBOR"), "a PNG");
    let view = c.call("sim.view", json!({ "id": id })).await.unwrap();
    assert_eq!(view["input"], false);
    let refused = c.call("sim.tap", json!({ "id": id, "x": 0.5, "y": 0.5 })).await.unwrap_err();
    assert!(refused.to_string().contains("set it up in Settings"), "{refused}");

    // One click installs serve-sim into Bosun's own folder.
    c.call("sim.setup", json!({ "platform": "ios" })).await.unwrap();
    let ios = settled(&c, "ios").await;
    assert!(ios["job"].is_null(), "{ios}");
    assert_eq!(ios["state"], "ready");
    let prefix = home.path().join("tools/serve-sim");
    assert!(log(bin.path()).contains(&format!(
        "npm install --prefix {} --no-audit --no-fund serve-sim@0.1.50",
        prefix.display()
    )));

    // Live view and input.
    let view = c.call("sim.view", json!({ "id": id })).await.unwrap();
    assert_eq!(view["stream_url"], "http://127.0.0.1:3199/stream.mjpeg");
    assert_eq!(view["input"], true);
    c.call("sim.tap", json!({ "id": id, "x": 0.25, "y": 0.75 })).await.unwrap();
    c.call("sim.type", json!({ "id": id, "text": "hello there" })).await.unwrap();
    c.call("sim.button", json!({ "id": id, "name": "home" })).await.unwrap();
    c.call("sim.swipe", json!({ "id": id, "x": 0.5, "y": 0.8, "x2": 0.5, "y2": 0.2 })).await.unwrap();
    let l = log(bin.path());
    assert!(l.contains(&format!("serve-sim tap 0.2500 0.7500 -d {UDID}")), "{l}");
    assert!(l.contains(&format!("serve-sim type -d {UDID} -- hello there")));
    assert!(l.contains(&format!("serve-sim button home -d {UDID}")));
    assert!(l.contains(r#"serve-sim gesture [{"type":"begin","x":0.5,"y":0.8}"#), "{l}");

    // A bot uses the same device through its tools.
    let bot = make_bot(&c, "Tester").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let listed = text_of(&say(&c, chat, "[[show:sim_list {}]]").await);
    assert!(listed.contains(&format!("iPhone 17 (iOS 26.2), booted, id ios:{UDID}")), "{listed}");
    let acted = text_of(&say(&c, chat, r#"[[show:sim_act {"actions":[{"type":"tap","x":0.1,"y":0.2},{"type":"button","name":"lock"}]}]]"#).await);
    assert!(acted.contains("Done on iPhone 17"), "{acted}");
    assert!(log(bin.path()).contains(&format!("serve-sim button side_button -d {UDID}")));
    let launched = text_of(&say(&c, chat, r#"[[show:sim_launch {"app":"com.example.app"}]]"#).await);
    assert!(launched.contains("Opened com.example.app on iPhone 17"), "{launched}");
    // Its panel shows the device it used.
    assert_eq!(c.call("sim.used", json!({ "bot_id": bot["id"] })).await.unwrap(), id);

    // It reads the screen as text and taps by ref; a link opens; other letters are pasted.
    let seen = text_of(&say(&c, chat, "[[show:sim_inspect {}]]").await);
    assert!(seen.contains("@e1 button \"Sign In\" at 0.25,0.25"), "{seen}");
    assert!(seen.contains("@e2 text field \"Email\""), "{seen}");
    let acted = text_of(&say(&c, chat, r#"[[show:sim_act {"actions":[{"type":"tap","ref":"@e1"},{"type":"open","url":"myapp://home"},{"type":"type","text":"café"}]}]]"#).await);
    assert!(acted.contains("Done on iPhone 17"), "{acted}");
    let l = log(bin.path());
    assert!(l.contains(&format!("serve-sim tap 0.2500 0.2500 -d {UDID}")), "{l}");
    assert!(l.contains(&format!("xcrun simctl openurl {UDID} myapp://home")), "{l}");
    assert!(l.contains(&format!("serve-sim paste -d {UDID} -- café")), "{l}");
    let unknown =
        text_of(&say(&c, chat, r#"[[show:sim_act {"actions":[{"type":"tap","ref":"@e9"}]}]]"#).await);
    assert!(unknown.contains("no element @e9: look with sim_inspect first"), "{unknown}");

    // The owner picks another device in the panel: that is the bot's now.
    c.call("sim.use", json!({ "bot_id": bot["id"], "id": id })).await.unwrap();
    assert!(c.call("sim.use", json!({ "bot_id": bot["id"], "id": "ios:nope" })).await.is_err());

    c.call("sim.shutdown", json!({ "id": id })).await.unwrap();
    assert!(log(bin.path()).contains(&format!("serve-sim --kill {UDID}")));
    assert_eq!(status(&c).await["ios"]["devices"][0]["state"], "shutdown");
    h.stop().await;
}

#[tokio::test]
async fn android_sets_up_with_one_click_boots_headless_and_takes_input() {
    let home = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    fakes(bin.path());
    let h = start(home.path(), bin.path()).await;
    let c = client(&h).await;

    let android = status(&c).await["android"].clone();
    assert_eq!(android["state"], "setup");
    assert!(android["setup"].as_str().unwrap().contains("accepts the Android SDK licence"));

    c.call("sim.setup", json!({ "platform": "android" })).await.unwrap();
    let android = settled(&c, "android").await;
    assert!(android["job"].is_null(), "{android}");
    assert_eq!(android["state"], "ready", "{android} {}", log(bin.path()));
    let l = log(bin.path());
    assert!(l.contains("sdkmanager --sdk_root="), "{l}");
    assert!(l.contains("platform-tools emulator system-images;android-35;google_apis;arm64-v8a"));
    assert!(l.contains("avdmanager create avd -n Bosun_Pixel"));
    let id = "android:Bosun_Pixel";
    assert_eq!(android["devices"][0]["id"], id);
    assert_eq!(android["devices"][0]["name"], "Bosun Pixel");

    c.call("sim.boot", json!({ "id": id })).await.unwrap();
    assert!(log(bin.path()).contains("emulator -avd Bosun_Pixel -no-window -no-audio -no-boot-anim"));
    assert_eq!(status(&c).await["android"]["devices"][0]["state"], "booted");
    let view = c.call("sim.view", json!({ "id": id })).await.unwrap();
    assert_eq!(view["stream_url"], "", "Android is shown with screenshots");
    assert!(
        c.call("sim.screenshot", json!({ "id": id })).await.unwrap().as_str().unwrap().starts_with("iVBOR")
    );
    c.call("sim.tap", json!({ "id": id, "x": 0.5, "y": 0.25 })).await.unwrap();
    c.call("sim.type", json!({ "id": id, "text": "hi there" })).await.unwrap();
    c.call("sim.button", json!({ "id": id, "name": "back" })).await.unwrap();
    // A bot reads the screen from uiautomator and taps by ref.
    let bot = make_bot(&c, "Droid").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let seen = text_of(&say(&c, chat, "[[show:sim_inspect {}]]").await);
    assert!(seen.contains("@e1 Button \"Continue\" at 0.20,0.15"), "{seen}");
    say(&c, chat, r#"[[show:sim_act {"actions":[{"type":"tap","ref":"@e1"}]}]]"#).await;
    assert!(log(bin.path()).contains("adb -s emulator-5554 shell input tap 200 300"), "{}", log(bin.path()));
    let l = log(bin.path());
    assert!(l.contains("adb -s emulator-5554 shell input tap 500 500"), "{l}");
    assert!(l.contains("adb -s emulator-5554 shell input text 'hi%sthere'"), "{l}");
    assert!(l.contains("adb -s emulator-5554 shell input keyevent KEYCODE_BACK"));
    c.call("sim.shutdown", json!({ "id": id })).await.unwrap();
    assert_eq!(status(&c).await["android"]["devices"][0]["state"], "shutdown");
    h.stop().await;
}

#[tokio::test]
async fn without_xcode_or_homebrew_it_says_what_to_install() {
    let home = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(bin.path()).unwrap();
    let h = start(home.path(), bin.path()).await;
    let c = client(&h).await;
    let s = status(&c).await;
    assert_eq!(s["ios"]["state"], "unavailable");
    assert!(s["ios"]["reason"].as_str().unwrap().contains("Install Xcode from the App Store"), "{s}");
    assert_eq!(s["android"]["state"], "unavailable");
    assert!(s["android"]["reason"].as_str().unwrap().contains("Homebrew"));
    h.stop().await;
}

/// The real thing, on this computer: serve-sim installed by the one-click setup, a real iPhone
/// simulator, and a bot (the fake harness, so no quota) using its tools to read the screen, tap
/// by ref, type and open a link. Run with `BOSUN_SMOKE_REAL_SIM=1` (name a device with
/// `BOSUN_SMOKE_SIM`, else the first iPhone).
#[tokio::test]
async fn smoke_a_bot_uses_a_real_iphone_simulator() {
    if std::env::var("BOSUN_SMOKE_REAL_SIM").as_deref() != Ok("1") {
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let h = start_with(home.path(), |_| {}).await;
    let c = client(&h).await;
    c.call("sim.setup", json!({ "platform": "ios" })).await.unwrap();
    let ios = eventually(|| async {
        let p = status(&c).await["ios"].clone();
        p["job"].is_null().then_some(p)
    })
    .await;
    assert_eq!(ios["state"], "ready", "{ios}");
    let want = std::env::var("BOSUN_SMOKE_SIM").unwrap_or_default();
    let dev = ios["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| {
            if want.is_empty() {
                d["name"].as_str().unwrap().starts_with("iPhone")
            } else {
                d["name"] == want.as_str()
            }
        })
        .expect("an iPhone simulator")
        .clone();
    let (id, name) = (dev["id"].as_str().unwrap().to_string(), dev["name"].as_str().unwrap().to_string());
    let was_booted = dev["state"] == "booted";

    let bot = make_bot(&c, "Tester").await;
    let chat = bot["chat_id"].as_str().unwrap();
    let bot_id = bot["id"].as_str().unwrap();
    let tool = |call: String| {
        let c = &c;
        async move { text_of(&say(c, chat, &format!("[[show:{call}]]")).await) }
    };
    let said = tool(format!(r#"sim_boot {{"device":"{id}"}}"#)).await;
    assert!(said.contains("is booted"), "{said}");
    assert_eq!(
        c.call("sim.used", json!({ "bot_id": bot_id })).await.unwrap(),
        id,
        "its panel shows this device"
    );
    let dev_arg = format!(r#""device":"{id}""#);
    let said = tool(format!(r#"sim_launch {{{dev_arg},"app":"com.apple.Preferences"}}"#)).await;
    assert!(said.contains("Opened com.apple.Preferences"), "{said}");

    // Read the screen as text, then tap "General" by its ref.
    let screen = eventually(|| async {
        let s = tool(format!("sim_inspect {{{dev_arg}}}")).await;
        s.contains("\"General\"").then_some(s)
    })
    .await;
    let general =
        screen.lines().find(|l| l.contains("\"General\"")).unwrap().split(' ').next().unwrap().to_string();
    let said = tool(format!(
        r#"sim_act {{{dev_arg},"actions":[{{"type":"tap","ref":"{general}"}},{{"type":"wait","ms":1200}}]}}"#
    ))
    .await;
    assert!(said.contains(&format!("Done on {name}")), "{said}");
    let inside = eventually(|| async {
        let s = tool(format!("sim_inspect {{{dev_arg}}}")).await;
        s.contains("\"About\"").then_some(s)
    })
    .await;
    assert!(inside.contains("\"About\""), "{inside}");

    // Back to the top, into the search field, and type (one ASCII, one not).
    tool(format!(r#"sim_launch {{{dev_arg},"app":"com.apple.Preferences"}}"#)).await;
    let top = eventually(|| async {
        let s = tool(format!("sim_inspect {{{dev_arg}}}")).await;
        s.lines().any(|l| l.contains("text field")).then_some(s)
    })
    .await;
    let field =
        top.lines().find(|l| l.contains("text field")).unwrap().split(' ').next().unwrap().to_string();
    tool(format!(r#"sim_act {{{dev_arg},"actions":[{{"type":"tap","ref":"{field}"}},{{"type":"wait","ms":800}},{{"type":"type","text":"wallpaper"}},{{"type":"wait","ms":800}}]}}"#)).await;
    let typed = eventually(|| async {
        let s = tool(format!("sim_inspect {{{dev_arg}}}")).await;
        s.to_lowercase().contains("value \"wallpaper\"").then_some(s)
    })
    .await;
    assert!(typed.to_lowercase().contains("wallpaper"), "{typed}");
    tool(format!(r#"sim_act {{{dev_arg},"actions":[{{"type":"tap","ref":"{field}"}},{{"type":"type","text":" café"}},{{"type":"wait","ms":800}}]}}"#)).await;
    let pasted = eventually(|| async {
        let s = tool(format!("sim_inspect {{{dev_arg}}}")).await;
        s.contains("café").then_some(s)
    })
    .await;
    assert!(pasted.contains("café"), "{pasted}");

    // A link opens on the device.
    let said = tool(format!(r#"sim_act {{{dev_arg},"actions":[{{"type":"open","url":"https://example.com"}},{{"type":"wait","ms":2500}}]}}"#)).await;
    assert!(said.contains("Done on"), "{said}");
    let shot = tool(format!("sim_screenshot {{{dev_arg}}}")).await;
    assert!(!shot.contains("rror"), "{shot}");

    if !was_booted {
        c.call("sim.shutdown", json!({ "id": id })).await.unwrap();
    }
    h.stop().await;
}
