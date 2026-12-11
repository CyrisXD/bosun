fn main() {
    let arg = std::env::args().nth(1);
    match arg.as_deref() {
        Some("--version" | "-V") => println!("bosund {}", bosund::VERSION),
        _ => {
            eprintln!("bosund {}: the daemon core arrives in M1", bosund::VERSION);
            std::process::exit(2);
        }
    }
}
