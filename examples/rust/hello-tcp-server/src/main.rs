use core::net::SocketAddr;
use core::pin::pin;

use anyhow::Context as _;
use clap::Parser;
use tokio::net::TcpListener;
use tokio::{select, signal, spawn};
use tracing::{info, warn};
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
    /// Address to serve `wrpc-examples:hello/handler.hello` on
    #[arg(default_value = "[::1]:7761")]
    addr: String,
}

#[derive(Clone, Copy)]
struct Server {
    addr: SocketAddr,
}

impl bindings::exports::wrpc_examples::hello::handler::Handler for Server {
    async fn hello(&self) -> std::io::Result<String> {
        info!(addr = ?self.addr, "received hello");
        Ok("hello from Rust".to_string())
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().init();

    let Args { addr } = Args::parse();
    let lis = TcpListener::bind(&addr)
        .await
        .with_context(|| format!("failed to bind TCP listener on `{addr}`"))?;
    let shutdown = signal::ctrl_c();
    let mut shutdown = pin!(shutdown);
    loop {
        let (stream, addr) = select! {
            res = lis.accept() => match res {
                Ok(conn) => conn,
                Err(err) => {
                    warn!(?err, "failed to accept connection");
                    continue;
                }
            },
            res = &mut shutdown => return res.context("failed to listen for ^C"),
        };
        if let Err(err) = stream.set_nodelay(true) {
            warn!(?err, "failed to set `TCP_NODELAY`");
        }
        let (rx, tx) = stream.into_split();
        spawn(async move {
            if let Err(err) = Listener::new(tx, rx)
                .serve(&bindings::Exports(Server { addr }))
                .await
            {
                warn!(?addr, ?err, "failed to serve connection");
            }
        });
    }
}
