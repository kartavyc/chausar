//! `cargo run -p chausar-market --example check -- <dir>`: the playbook check with every module
//! the engine ships, using this crate's market code. `chausar playbook check` does the same.

fn modules() -> Vec<Box<dyn chausar_kernel::Module>> {
    let mut all: Vec<Box<dyn chausar_kernel::Module>> =
        chausar_engine::modules().into_iter().filter(|m| m.name() != "market").collect();
    all.push(Box::new(chausar_market::Market::new(modules)));
    all
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = args.iter().find(|a| !a.starts_with("--")).expect("give a playbook folder");
    let code = chausar_market::cli::playbook_check(
        std::path::Path::new(dir),
        std::sync::Arc::new(modules),
        args.iter().any(|a| a == "--json"),
        args.iter().any(|a| a == "--strict"),
    )
    .await;
    std::process::exit(code);
}
