use core::net::SocketAddr;
use core::pin::{Pin, pin};

use anyhow::{Context as _, bail};
use bytes::Bytes;
use clap::Parser;
use futures::Stream;
use rcgen::{CertifiedKey, generate_simple_self_signed};
use rustls::pki_types::PrivatePkcs8KeyDer;
use tokio::{select, signal, spawn};
use tracing::warn;
use web_transport_quinn::{Request, ServerBuilder, SessionError, WebTransportError, quinn};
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
    #[arg(default_value = "[::1]:4434")]
    addr: SocketAddr,
}

#[derive(Clone, Copy)]
struct Server;

impl bindings::exports::wrpc_examples::streams::handler::Handler for Server {
    async fn echo(
        &self,
        Req { numbers, bytes }: Req,
    ) -> std::io::Result<(
        Pin<Box<dyn Stream<Item = Vec<u64>> + Send>>,
        Pin<Box<dyn Stream<Item = Bytes> + Send>>,
    )> {
        Ok((numbers, bytes))
    }
}

async fn serve_conn(conn: quinn::Incoming) -> anyhow::Result<()> {
    let conn = conn.await.context("failed to accept QUIC connection")?;
    let req = Request::accept(conn)
        .await
        .context("failed to accept WebTransport session request")?;
    let conn = req
        .ok()
        .await
        .context("failed to establish WebTransport connection")?;
    loop {
        let (tx, rx) = match conn.accept_bi().await {
            Ok(stream) => stream,
            Err(SessionError::WebTransportError(WebTransportError::Closed(0, ..))) => return Ok(()),
            Err(err) => return Err(err).context("failed to accept stream"),
        };
        spawn(async move {
            if let Err(err) = Listener::new(tx, rx)
                .serve(&bindings::Exports(Server))
                .await
            {
                warn!(?err, "failed to serve stream");
            }
        });
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().init();

    let Args { addr } = Args::parse();

    let CertifiedKey { cert, signing_key } = generate_simple_self_signed([
        "localhost".to_string(),
        "::1".to_string(),
        "127.0.0.1".to_string(),
    ])
    .context("failed to generate server certificate")?;

    let ep = ServerBuilder::default()
        .with_addr(addr)
        .with_certificate(
            vec![cert.into()],
            PrivatePkcs8KeyDer::from(signing_key.serialize_der()).into(),
        )
        .context("failed to create server endpoint")?;

    let shutdown = signal::ctrl_c();
    let mut shutdown = pin!(shutdown);
    loop {
        let conn = select! {
            conn = quinn::Endpoint::accept(&ep) => conn,
            res = &mut shutdown => return res.context("failed to listen for ^C"),
        };
        let Some(conn) = conn else {
            bail!("endpoint closed");
        };
        spawn(async move {
            if let Err(err) = serve_conn(conn).await {
                warn!(?err, "failed to serve connection");
            }
        });
    }
}
