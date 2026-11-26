use core::net::SocketAddr;
use core::pin::{Pin, pin};

use anyhow::Context as _;
use bytes::Bytes;
use clap::Parser;
use futures::Stream;
use tokio::net::TcpListener;
use tokio::{select, signal, spawn};
use tracing::{info, warn};
use wrpc::Listener;

mod bindings {
    wrpc::generate!({
        with: {
            "wrpc-examples:streams/handler": generate,
        }
    });
}

use bindings::exports::wrpc_examples::streams::handler::Req;

#[derive(Parser, Debug)]
#[command(author, version, about, long_about = None)]
struct Args {
    /// Address to serve `wrpc-examples:streams/handler.echo` on
    #[arg(default_value = "[::1]:7762")]
    addr: String,
}

#[derive(Clone, Copy)]
struct Server {
    addr: SocketAddr,
}

impl bindings::exports::wrpc_examples::streams::handler::Handler for Server {
    async fn echo(
        &self,
        Req { numbers, bytes }: Req,
    ) -> std::io::Result<(
        Pin<Box<dyn Stream<Item = Vec<u64>> + Send>>,
        Pin<Box<dyn Stream<Item = Bytes> + Send>>,
    )> {
        info!(addr = ?self.addr, "received echo");
        Ok((numbers, bytes))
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
