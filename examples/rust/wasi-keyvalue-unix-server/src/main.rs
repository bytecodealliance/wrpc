use core::pin::pin;

use std::path::PathBuf;

use anyhow::Context as _;
use clap::Parser;
use tokio::net::UnixListener;
use tokio::{fs, select, signal, spawn};
use tracing::warn;
use wrpc::Listener;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Path to serve `wasi:keyvalue` on
    #[arg(default_value = "/tmp/wrpc/wasi/keyvalue.sock")]
    path: PathBuf,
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
    let exports = wrpc_wasi_keyvalue::Exports(wrpc_wasi_keyvalue_mem::Handler::default());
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
        let exports = exports.clone();
        spawn(async move {
            if let Err(err) = Listener::new(tx, rx).serve(&exports).await {
                warn!(?err, "failed to serve connection");
            }
        });
    }
}
