use anyhow::Context as _;
use clap::Parser;
use tracing::instrument;

pub const DEFAULT_ADDR: &str = "[::1]:7761";

const DEFAULT_TIMEOUT: &str = "10s";

/// TCP transport
#[derive(Parser, Debug)]
pub enum Command {
    Serve(ServeArgs),
}

/// Serve a reactor component
///
/// Received `future`s and `stream`s are not buffered, so the guest must read the ones of an
/// invocation concurrently: if the peer interleaves them, a guest reading one `stream` to its end
/// before another one stalls the invocation indefinitely, which `--timeout` does not end.
#[derive(Parser, Debug)]
pub struct ServeArgs {
    /// Limit on how long a read from or a write to a connection may wait on the peer
    #[arg(long, default_value = DEFAULT_TIMEOUT)]
    timeout: humantime::Duration,

    /// Limit on the length of a string in bytes and of a list in elements decoded from parameters
    #[arg(long, default_value_t = wrpc_wasmtime::DEFAULT_MAX_LEN)]
    max_len: u32,

    /// Address to listen for export invocations on
    #[arg(long, default_value = DEFAULT_ADDR)]
    export: String,

    /// Environment variable to set for the component, in `NAME=VALUE` form
    #[arg(long = "env", value_name = "NAME=VALUE", value_parser = parse_env)]
    envs: Vec<(Box<str>, Box<str>)>,

    /// Path or URL to Wasm reactor component
    workload: Box<str>,

    /// Arguments to pass to the component
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<Box<str>>,
}

fn parse_env(s: &str) -> anyhow::Result<(Box<str>, Box<str>)> {
    let (key, val) = s
        .split_once('=')
        .with_context(|| format!("invalid `--env` value `{s}`: expected `NAME=VALUE`"))?;
    Ok((key.into(), val.into()))
}

#[instrument(level = "trace", ret(level = "trace"))]
pub async fn handle_serve(
    ServeArgs {
        timeout,
        max_len,
        export,
        envs,
        ref workload,
        args,
    }: ServeArgs,
) -> anyhow::Result<()> {
    let lis = tokio::net::TcpListener::bind(&export)
        .await
        .with_context(|| format!("failed to bind TCP listener on `{export}`"))?;
    crate::serve(lis, *timeout, max_len, envs, workload, args).await
}

#[instrument(level = "trace", ret(level = "trace"))]
pub async fn run(cmd: Command) -> anyhow::Result<()> {
    match cmd {
        Command::Serve(args) => handle_serve(args).await,
    }
}
