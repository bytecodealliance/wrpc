use core::net::SocketAddr;
use core::pin::{Pin, pin};

use std::sync::Arc;

use anyhow::{Context as _, bail};
use bytes::Bytes;
use clap::Parser;
use futures::Stream;
use quinn::crypto::rustls::QuicServerConfig;
use quinn::{ApplicationClose, ConnectionError, Endpoint, Incoming, ServerConfig};
use rcgen::{CertifiedKey, generate_simple_self_signed};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::version::TLS13;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::task::JoinSet;
use tokio::{select, signal, spawn};
use tracing::{debug, error, info, warn};
use wrpc::{Header, Listener};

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
    #[arg(default_value = "[::1]:4433")]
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

async fn serve(
    tx: impl AsyncWrite + Send + Unpin,
    rx: impl AsyncRead + Send + Unpin,
) -> anyhow::Result<()> {
    let mut lis = Listener::new(tx, rx);
    while let Some((Header { instance, name }, srv)) = lis.accept().await? {
        let Ok(fut) = bindings::handle(&Server, &instance, &name, srv) else {
            bail!("`{instance}#{name}` is not exported");
        };
        fut.await?;
    }
    Ok(())
}

async fn serve_conn(conn: Incoming) -> anyhow::Result<()> {
    let conn = conn.await.context("failed to establish QUIC connection")?;
    loop {
        let (tx, rx) = match conn.accept_bi().await {
            Ok(stream) => stream,
            Err(ConnectionError::ApplicationClosed(ApplicationClose { error_code, .. }))
                if error_code.into_inner() == 0 =>
            {
                return Ok(());
            }
            Err(err) => return Err(err).context("failed to accept stream"),
        };
        spawn(async move {
            if let Err(err) = serve(tx, rx).await {
                warn!(?err, "failed to serve stream");
            } else {
                info!("stream successfully served");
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
    let cert = CertificateDer::from(cert);

    let conf = rustls::ServerConfig::builder_with_protocol_versions(&[&TLS13])
        .with_no_client_auth() // TODO: verify client cert
        .with_single_cert(
            vec![cert],
            PrivatePkcs8KeyDer::from(signing_key.serialize_der()).into(),
        )
        .context("failed to create server config")?;

    let conf: QuicServerConfig = conf
        .try_into()
        .context("failed to convert rustls client config to QUIC server config")?;

    let ep = Endpoint::server(ServerConfig::with_crypto(Arc::new(conf)), addr)
        .context("failed to create server endpoint")?;

    let shutdown = signal::ctrl_c();
    let mut shutdown = pin!(shutdown);
    let mut tasks = JoinSet::new();
    loop {
        select! {
            conn = ep.accept() => {
                let Some(conn) = conn else {
                    bail!("endpoint closed");
                };
                debug!("connection accepted");
                tasks.spawn(async move {
                    if let Err(err) = serve_conn(conn).await {
                        warn!(?err, "failed to serve connection");
                    }
                });
            }
            Some(res) = tasks.join_next() => {
                if let Err(err) = res {
                    error!(?err, "failed to join task");
                }
            }
            res = &mut shutdown => return res.context("failed to listen for ^C"),
        }
    }
}
