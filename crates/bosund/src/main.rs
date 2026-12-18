use std::sync::Mutex;

fn main() -> anyhow::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => {
            println!("bosund {}", bosund::VERSION);
            return Ok(());
        }
        // Inside a Linux sandbox: carries its few allowed ports out (see `netrelay`).
        Some("net-relay") => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            std::process::exit(bosund::netrelay::run_inside(&args));
        }
        Some("--help" | "-h") => {
            println!(
                "bosund {}\n\nRuns the Bosun daemon.\n\nEnvironment:\n  BOSUN_HOME   data dir (default ~/.bosun)\n  BOSUN_PORT   port (default {})\n  BOSUN_BIND   address (default 127.0.0.1)",
                bosund::VERSION,
                bosund::config::DEFAULT_PORT
            );
            return Ok(());
        }
        _ => {}
    }
    let config = bosund::Config::from_env();
    // A demo home starts empty each time, before the log file is opened in it. The lock lives
    // next to the home, outside what is wiped, and is held for the daemon's whole life, so a
    // second demo daemon cannot wipe the home of one that is still running.
    let _demo_lock = if config.demo {
        match bosund::demo::claim_home(&config) {
            Ok(lock) => Some(lock),
            Err(e) => {
                bosund::demo::note_failure(&config.home, &e);
                return Err(e);
            }
        }
    } else {
        None
    };
    std::fs::create_dir_all(config.logs_dir())?;
    let log =
        std::fs::OpenOptions::new().create(true).append(true).open(config.logs_dir().join("bosund.log"))?;
    tracing_subscriber::fmt().with_ansi(false).with_writer(Mutex::new(log)).init();

    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    rt.block_on(async {
        let handle = bosund::start(config).await?;
        println!("bosund listening on {}", handle.addr);
        let daemon = handle.daemon.clone();
        tokio::spawn(async move {
            let _ = tokio::signal::ctrl_c().await;
            daemon.shutdown.cancel();
        });
        handle.wait().await;
        anyhow::Ok(())
    })
}
