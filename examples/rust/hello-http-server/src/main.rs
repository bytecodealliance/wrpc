use std::net::SocketAddr;

use anyhow::Context as _;
use axum::Router;
use axum::body::Body;
use axum::response::{IntoResponse as _, Response};
use axum::routing::post;
use clap::Parser;
use http_body_util::BodyExt as _;
use tokio::net::TcpListener;
use tokio::signal;
use tracing::{error, warn};
use wrpc::ServeError;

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
    /// Address to serve `wrpc-examples:hello/handler.hello` on, using HTTP/1.1 and HTTP/2
    #[arg(default_value = "[::1]:7763")]
    addr: SocketAddr,
}

#[derive(Clone, Copy)]
struct Handler;

impl bindings::exports::wrpc_examples::hello::handler::Handler for Handler {
    async fn hello(&self) -> std::io::Result<String> {
        Ok("hello from Rust".to_string())
    }
}

async fn serve(body: Body) -> Response {
    match wrpc::http::serve(body, &bindings::Exports(Handler)).await {
        Ok(res) => res.map(|body| {
            Body::new(body.map_err(|err| {
                if let ServeError::Request(..) = err {
                    warn!(?err, "failed to serve invocation");
                } else {
                    error!(?err, "failed to serve invocation");
                }
                err
            }))
        }),
        Err(err) => {
            let status = wrpc::http::error_status(&err);
            if status.is_client_error() {
                warn!(?err, "failed to serve invocation");
            } else {
                error!(?err, "failed to serve invocation");
            }
            status.into_response()
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().init();

    let Args { addr } = Args::parse();
    let lis = TcpListener::bind(addr)
        .await
        .with_context(|| format!("failed to bind TCP listener on `{addr}`"))?;
    axum::serve(lis, Router::new().route("/", post(serve)))
        .with_graceful_shutdown(async {
            if let Err(err) = signal::ctrl_c().await {
                error!(?err, "failed to listen for ^C");
            }
        })
        .await
        .context("failed to serve")
}
