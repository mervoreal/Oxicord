//! `oxicord-server` binary: local-first infrastructure for Oxicord clients.

use std::{io::Write, net::SocketAddr, sync::Arc};

use oxicord_server::{FileStore, PgStore, ServerState, Store, app};

fn usage() -> &'static str {
    "\
oxicord-server - local Oxicord server

  --bind ADDR            listen address (default 127.0.0.1:8787)
  --data-dir DIR         durable file store (default $OXICORD_DATA_DIR or ./oxicord-data)
  --database-url URL     use PostgreSQL instead of the file store
                         (default $OXICORD_DATABASE_URL)

Never contacts Discord. Message payloads are stored opaquely.
"
}

#[tokio::main]
async fn main() {
    let mut bind = "127.0.0.1:8787".to_owned();
    let mut data_dir = std::env::var("OXICORD_DATA_DIR").unwrap_or_else(|_| "oxicord-data".into());
    let mut database_url = std::env::var("OXICORD_DATABASE_URL").ok();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bind" => {
                let Some(value) = args.next() else {
                    eprintln!("--bind needs an address");
                    std::process::exit(2);
                };
                bind = value;
            }
            "--data-dir" => {
                let Some(value) = args.next() else {
                    eprintln!("--data-dir needs a path");
                    std::process::exit(2);
                };
                data_dir = value;
            }
            "--database-url" => {
                let Some(value) = args.next() else {
                    eprintln!("--database-url needs a connection string");
                    std::process::exit(2);
                };
                database_url = Some(value);
            }
            "-h" | "--help" => {
                print!("{}", usage());
                return;
            }
            other => {
                eprintln!("unknown argument {other}");
                std::process::exit(2);
            }
        }
    }

    let store: Arc<dyn Store> = match database_url {
        Some(url) => match PgStore::connect(&url).await {
            Ok(store) => {
                eprintln!("oxicord-server: using PostgreSQL");
                Arc::new(store)
            }
            Err(error) => {
                eprintln!("oxicord-server: {error}");
                std::process::exit(1);
            }
        },
        None => match FileStore::open(&data_dir) {
            Ok(store) => {
                eprintln!("oxicord-server: data directory {}", store.path().display());
                Arc::new(store)
            }
            Err(error) => {
                eprintln!("oxicord-server: {error}");
                std::process::exit(1);
            }
        },
    };

    let state = Arc::new(ServerState::new(store));
    let listener = match tokio::net::TcpListener::bind(&bind).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("oxicord-server: cannot bind {bind}: {error}");
            std::process::exit(1);
        }
    };
    let address = listener.local_addr().unwrap_or_else(|_| SocketAddr::from(([127, 0, 0, 1], 0)));
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "oxicord-server listening on http://{address}");
    let _ = stdout.flush();
    eprintln!("oxicord-server: listening on http://{address}");

    if let Err(error) = axum::serve(listener, app(state))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
    {
        eprintln!("oxicord-server: {error}");
        std::process::exit(1);
    }
}
