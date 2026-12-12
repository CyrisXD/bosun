use std::sync::Mutex;

fn main() -> anyhow::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => {
            println!("bosund {}", bosund::VERSION);
            return Ok(());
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
    // A demo home starts empty each time, before the log file is opened in it.
    if config.demo {
        bosund::demo::prepare_home(&config.home)?;
    }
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
