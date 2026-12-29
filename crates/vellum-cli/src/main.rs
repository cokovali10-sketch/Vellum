//! Vellum CLI — Local-first Knowledge & Task OS (Markdown + CRDT + BM25 + Tasks).

use std::env;
use std::process::ExitCode;
use vellum_markdown::parse_markdown_page;
use vellum_search::SearchIndex;
use vellum_storage::Vault;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        print_help();
        return ExitCode::SUCCESS;
    }

    match args[0].as_str() {
        "version" | "--version" | "-V" => {
            println!("vellum {}", VERSION);
            ExitCode::SUCCESS
        }
        "help" | "--help" | "-h" => {
            print_help();
            ExitCode::SUCCESS
        }
        "init" => cmd_init(&args[1..]),
        "new" => cmd_new(&args[1..]),
        "list" => cmd_list(&args[1..]),
        "search" => cmd_search(&args[1..]),
        "backlinks" => cmd_backlinks(&args[1..]),
        "status" => cmd_status(&args[1..]),
        "mcp" => cmd_mcp(&args[1..]),
        "ui" => cmd_ui(&args[1..]),
        other => {
            eprintln!("Unknown command '{}'. Run `vellum help`.", other);
            ExitCode::from(2)
        }
    }
}

fn print_help() {
    println!(
        "Vellum {} — Local-first Knowledge & Task OS (Notes · Blocks · Tasks · CRDT)\n\n\
USAGE:\n\
    vellum init [vault_dir]               Initialize a local-first Vellum vault\n\
    vellum new <title> [body] [--vault d] Create a Markdown page atomically\n\
    vellum list [--vault d]               List all pages in the vault\n\
    vellum search <query> [--vault d]     Instant offline BM25 full-text search\n\
    vellum backlinks [--vault d]          Show [[WikiLink]] backlink graph\n\
    vellum status [--vault d]             Show vault health, pages, links, tasks and DB engine\n\
    vellum mcp [--vault d]                Start stdio JSON-RPC 2.0 MCP server (4 vault tools)\n\
    vellum ui [--vault d] [--port 8799]   Launch loopback Glassmorphism web UI (127.0.0.1)\n\
    vellum version                        Print version\n",
        VERSION
    );
}

fn vault_arg(args: &[String]) -> &str {
    args.windows(2)
        .find(|w| w[0] == "--vault")
        .map(|w| w[1].as_str())
        .unwrap_or(".")
}

fn cmd_init(args: &[String]) -> ExitCode {
    let dir = args
        .first()
        .filter(|s| !s.starts_with("--"))
        .map(String::as_str)
        .unwrap_or(".");
    let vault = Vault::new(dir);
    if let Err(e) = vault.init() {
        eprintln!("init failed: {}", e);
        return ExitCode::from(1);
    }
    let welcome = parse_markdown_page(
        "Welcome",
        "# Welcome to Vellum\n\nYour local-first Knowledge & Task OS.\n\n- [x] Vault initialized\n- [ ] Create your first linked note with [[Roadmap]] #start\n",
    );
    if let Err(e) = vault.save_page(&welcome) {
        eprintln!("failed to create welcome page: {}", e);
        return ExitCode::from(1);
    }
    println!("Initialized Vellum vault at {}", dir);
    ExitCode::SUCCESS
}

fn cmd_new(args: &[String]) -> ExitCode {
    let positional: Vec<&str> = args
        .iter()
        .filter(|s| !s.starts_with("--"))
        .map(String::as_str)
        .collect();
    let Some(title) = positional.first() else {
        eprintln!("Usage: vellum new <title> [body] [--vault dir]");
        return ExitCode::from(2);
    };
    let body = positional.get(1).copied().unwrap_or("");
    let vault = Vault::new(vault_arg(args));
    let page = parse_markdown_page(title, body);
    match vault.save_page(&page) {
        Ok(p) => {
            println!("Saved {} ({})", page.title, p.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("failed to save page: {}", e);
            ExitCode::from(1)
        }
    }
}

fn cmd_list(args: &[String]) -> ExitCode {
    let vault = Vault::new(vault_arg(args));
    match vault.list_pages() {
        Ok(pages) => {
            for p in pages {
                println!("  {} ({}) — {} blocks", p.title, p.slug, p.blocks.len());
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("list failed: {}", e);
            ExitCode::from(1)
        }
    }
}

fn cmd_search(args: &[String]) -> ExitCode {
    let Some(query) = args.iter().find(|s| !s.starts_with("--")) else {
        eprintln!("Usage: vellum search <query> [--vault dir]");
        return ExitCode::from(2);
    };
    let vault = Vault::new(vault_arg(args));
    let pages = match vault.list_pages() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("search failed: {}", e);
            return ExitCode::from(1);
        }
    };
    let mut idx = SearchIndex::default();
    for p in &pages {
        let body: String = p
            .blocks
            .iter()
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        idx.index_doc(&p.slug, &p.title, &body);
    }
    let hits = idx.search(query, 20);
    if hits.is_empty() {
        println!("No results for '{}'", query);
    } else {
        for h in hits {
            println!("  [{:.3}] {} ({})", h.score, h.title, h.doc_id);
        }
    }
    ExitCode::SUCCESS
}

fn cmd_ui(args: &[String]) -> ExitCode {
    let vault = Vault::new(vault_arg(args));
    if let Err(e) = vault.init() {
        eprintln!("failed to initialize vault: {}", e);
        return ExitCode::from(1);
    }
    let port = args
        .windows(2)
        .find(|w| w[0] == "--port")
        .and_then(|w| w[1].parse::<u16>().ok())
        .unwrap_or(8799);
    if let Err(e) = vellum_ui::serve_ui(&vault, port) {
        eprintln!("ui server error: {}", e);
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn cmd_mcp(args: &[String]) -> ExitCode {
    let vault = Vault::new(vault_arg(args));
    if let Err(e) = vault.init() {
        eprintln!("failed to initialize vault: {}", e);
        return ExitCode::from(1);
    }
    eprintln!(
        "[vellum-mcp] serving vault '{}' over stdio",
        vault.root_path().display()
    );
    vellum_mcp::serve_stdio(&vault);
    ExitCode::SUCCESS
}

fn cmd_status(args: &[String]) -> ExitCode {
    let vault = Vault::new(vault_arg(args));
    let pages = vault.list_pages().unwrap_or_default();
    let backlinks = vault.backlinks().unwrap_or_default();
    let board = vellum_tasks::TaskBoard::new("VEL");
    let db = vellum_db::Database::new("default");
    println!(
        "Vellum {} | vault={} | pages={} | backlink_targets={} | task_board={} ({:.0}% done) | db_engine={}",
        VERSION,
        vault.root_path().display(),
        pages.len(),
        backlinks.len(),
        board.prefix,
        board.completion_pct(),
        db.name
    );
    ExitCode::SUCCESS
}

fn cmd_backlinks(args: &[String]) -> ExitCode {
    let vault = Vault::new(vault_arg(args));
    match vault.backlinks() {
        Ok(map) => {
            if map.is_empty() {
                println!("No [[WikiLinks]] found yet.");
            } else {
                for (target, sources) in map {
                    println!("  [[{}]] <- {}", target, sources.join(", "));
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("backlinks failed: {}", e);
            ExitCode::from(1)
        }
    }
}
