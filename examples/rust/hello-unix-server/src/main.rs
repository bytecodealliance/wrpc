use core::pin::pin;

use std::path::PathBuf;

use anyhow::Context as _;
use clap::Parser;
use tokio::net::UnixListener;
use tokio::{fs, select, signal, spawn};
use tracing::warn;
use wrpc::Listener;

mod bindings {
    wrpc::generate!({
        with: {
            "wrpc-examples:hello/handler": generate,
        }
    });
}

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Path to serve `wrpc-examples:hello/handler.hello` on
    #[arg(default_value = "/tmp/wrpc/hello.sock")]
    path: PathBuf,
}

#[derive(Clone, Copy)]
struct Server;

impl bindings::exports::wrpc_examples::hello::handler::Handler for Server {
    async fn hello(&self) -> std::io::Result<String> {
        Ok("hello from Rust".to_string())
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().init();

    let Args { path } = Args::parse();

    if let Some(dir) = path.parent()
        && !dir.exists()
    {
        fs::create_dir_all(dir)
            .await
            .with_context(|| format!("failed to create `{}`", dir.display()))?;
    }
    let lis = UnixListener::bind(&path)
        .with_context(|| format!("failed to bind Unix listener on `{}`", path.display()))?;
    let shutdown = signal::ctrl_c();
    let mut shutdown = pin!(shutdown);
    loop {
        let (stream, ..) = select! {
            res = lis.accept() => match res {
                Ok(conn) => conn,
                Err(err) => {
                    warn!(?err, "failed to accept connection");
                    continue;
                }
            },
            res = &mut shutdown => return res.context("failed to listen for ^C"),
        };
        let (rx, tx) = stream.into_split();
        spawn(async move {
            if let Err(err) = Listener::new(tx, rx)
                .serve(&bindings::Exports(Server))
                .await
            {
                warn!(?err, "failed to serve connection");
            }
        });
    }
}
