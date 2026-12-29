#![cfg(all(unix, feature = "test-examples"))]

use core::time::Duration;

use std::env::consts::EXE_SUFFIX;
use std::ffi::OsStr;
use std::path::Path;

use anyhow::{Context as _, bail, ensure};
use tempfile::tempdir;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream, UdpSocket, UnixStream};
use tokio::process::{Child, Command};

#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn examples() -> anyhow::Result<()> {
    const READY_TIMEOUT: Duration = Duration::from_secs(60);
    const CLIENT_TIMEOUT: Duration = Duration::from_secs(60);

    const RUST: [&str; 23] = [
        "hello-http-client",
        "hello-http-server",
        "hello-http-tcp-proxy",
        "hello-quic-client",
        "hello-quic-server",
        "hello-tcp-client",
        "hello-tcp-server",
        "hello-unix-client",
        "hello-unix-server",
        "hello-web-client",
        "hello-web-server",
        "streams-quic-client",
        "streams-quic-server",
        "streams-tcp-client",
        "streams-tcp-server",
        "streams-web-client",
        "streams-web-server",
        "wasi-keyvalue-quic-client",
        "wasi-keyvalue-quic-server",
        "wasi-keyvalue-tcp-client",
        "wasi-keyvalue-tcp-server",
        "wasi-keyvalue-unix-server",
        "wasi-keyvalue-web-server",
    ];

    const COMPONENTS: [&str; 4] = [
        "hello-component-server",
        "hello-component-tcp-proxy",
        "resources-component-server",
        "wasi-keyvalue-component-server",
    ];

    const GO: [&str; 6] = [
        "hello-client/cmd/hello-client-tcp",
        "hello-server/cmd/hello-server-tcp",
        "streams-client/cmd/streams-client-tcp",
        "streams-server/cmd/streams-server-tcp",
        "wasi-keyvalue-client/cmd/wasi-keyvalue-tcp-client",
        "wasi-keyvalue-server/cmd/wasi-keyvalue-tcp-server",
    ];

    enum Addr<'a> {
        Tcp(&'a str),
        Udp(&'a str),
        Unix(&'a Path),
    }

    async fn listening(addr: &Addr<'_>) -> bool {
        match addr {
            Addr::Tcp(addr) => {
                let res = TcpStream::connect(addr).await;
                res.is_ok()
            }
            Addr::Udp(addr) => {
                let Ok(sock) = UdpSocket::bind("[::1]:0").await else {
                    return false;
                };
                let Ok(()) = sock.connect(addr).await else {
                    return false;
                };
                let Ok(..) = sock.send(&[0]).await else {
                    return false;
                };
                let mut buf = [0];
                let res =
                    tokio::time::timeout(Duration::from_millis(100), sock.recv(&mut buf)).await;
                res.is_err()
            }
            Addr::Unix(path) => {
                let res = UnixStream::connect(path).await;
                res.is_ok()
            }
        }
    }

    fn command(
        program: impl AsRef<OsStr>,
        args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    ) -> Command {
        let mut cmd = Command::new(program);
        cmd.args(args).kill_on_drop(true);
        cmd
    }

    async fn spawn_server(mut cmd: Command, addr: Addr<'_>) -> anyhow::Result<Child> {
        let mut child = cmd.spawn().context("failed to spawn server")?;
        let res = tokio::time::timeout(READY_TIMEOUT, async {
            loop {
                if let Some(status) = child.try_wait()? {
                    bail!("server exited with {status}");
                }
                if listening(&addr).await {
                    return anyhow::Ok(());
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .context("server did not start listening")?;
        res?;
        Ok(child)
    }

    async fn run<'a>(
        servers: impl IntoIterator<Item = (Command, Addr<'a>)>,
        mut client: Command,
    ) -> anyhow::Result<String> {
        let mut children = Vec::default();
        for (cmd, addr) in servers {
            let child = spawn_server(cmd, addr).await?;
            children.push(child);
        }
        let output = tokio::time::timeout(CLIENT_TIMEOUT, client.output())
            .await
            .context("client timed out")?;
        let output = output.context("failed to run client")?;
        let out = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        ensure!(output.status.success(), "client failed:\n{out}");
        for child in children {
            stop_server(child).await?;
        }
        Ok(out)
    }

    async fn tcp_addr() -> anyhow::Result<String> {
        let lis = TcpListener::bind("[::1]:0").await?;
        let addr = lis.local_addr()?;
        Ok(addr.to_string())
    }

    async fn udp_addr() -> anyhow::Result<String> {
        let sock = UdpSocket::bind("[::1]:0").await?;
        let addr = sock.local_addr()?;
        Ok(addr.to_string())
    }

    async fn stop_server(mut child: Child) -> anyhow::Result<()> {
        let status = child.try_wait()?;
        ensure!(status.is_none(), "server exited with {status:?}");
        child.kill().await?;
        Ok(())
    }

    fn assert_hello(out: &str, from: &str) -> anyhow::Result<()> {
        ensure!(
            out.contains(&format!("hello from {from}")),
            "unexpected output:\n{out}"
        );
        Ok(())
    }

    fn assert_streams(out: &str) -> anyhow::Result<()> {
        let mut numbers = Vec::default();
        let mut bytes = String::default();
        for line in out.lines() {
            if let Some((.., s)) = line.split_once("numbers: ") {
                numbers.extend(
                    s.split(|c: char| !c.is_ascii_digit())
                        .filter_map(|s| s.parse::<u64>().ok()),
                );
            } else if let Some((.., s)) = line.split_once("bytes: ") {
                let s = s
                    .strip_prefix("b\"")
                    .and_then(|s| s.strip_suffix('"'))
                    .unwrap_or(s);
                bytes.push_str(s);
            }
        }
        ensure!(
            numbers == (1..=10).collect::<Vec<_>>() && bytes == "foo bar baz",
            "unexpected output:\n{out}"
        );
        Ok(())
    }

    fn assert_keyvalue(out: &str) -> anyhow::Result<()> {
        ensure!(out.contains("key: foo"), "unexpected output:\n{out}");
        Ok(())
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let target = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .parent()
        .context("`CARGO_TARGET_TMPDIR` has no parent")?;

    let status = Command::new(env!("CARGO"))
        .args(["build", "--locked", "--target-dir"])
        .arg(target)
        .args(RUST.into_iter().flat_map(|pkg| ["-p", pkg]))
        .kill_on_drop(true)
        .status()
        .await
        .context("failed to call `cargo build`")?;
    ensure!(status.success(), "`cargo build` failed");

    let status = Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--target",
            "wasm32-wasip2",
            "--target-dir",
        ])
        .arg(target)
        .args(COMPONENTS.into_iter().flat_map(|pkg| ["-p", pkg]))
        .kill_on_drop(true)
        .status()
        .await
        .context("failed to call `cargo build`")?;
    ensure!(
        status.success(),
        "`cargo build --target wasm32-wasip2` failed"
    );

    let go = tempdir().context("failed to create temporary directory")?;
    let status = Command::new("go")
        .current_dir(root)
        .arg("build")
        .arg("-o")
        .arg(go.path())
        .args(GO.iter().map(|cmd| format!("./examples/go/{cmd}")))
        .kill_on_drop(true)
        .status()
        .await
        .context("failed to call `go build`")?;
    ensure!(status.success(), "`go build` failed");

    let rust = |name: &str| target.join("debug").join(format!("{name}{EXE_SUFFIX}"));
    let go = |name: &str| go.path().join(format!("{name}{EXE_SUFFIX}"));
    let component = |name: &str| {
        target
            .join("wasm32-wasip2")
            .join("debug")
            .join(format!("{}.wasm", name.replace('-', "_")))
    };
    let wasmtime = |export: &str, name: &str, args: &[&str]| {
        let mut cmd = command(
            env!("CARGO_BIN_EXE_wrpc-wasmtime"),
            ["tcp", "serve", "--export", export],
        );
        cmd.arg(component(name)).args(args);
        cmd
    };

    let addr = tcp_addr().await?;
    let out = run(
        [(command(rust("hello-tcp-server"), [&addr]), Addr::Tcp(&addr))],
        command(rust("hello-tcp-client"), [&addr]),
    )
    .await
    .context("hello TCP")?;
    assert_hello(&out, "Rust")?;

    let sock = tempdir().context("failed to create temporary directory")?;
    let sock = sock.path().join("hello.sock");
    let out = run(
        [(
            command(rust("hello-unix-server"), [&sock]),
            Addr::Unix(&sock),
        )],
        command(rust("hello-unix-client"), [&sock]),
    )
    .await
    .context("hello Unix")?;
    assert_hello(&out, "Rust")?;

    let addr = udp_addr().await?;
    let out = run(
        [(
            command(rust("hello-quic-server"), [&addr]),
            Addr::Udp(&addr),
        )],
        command(rust("hello-quic-client"), [&addr]),
    )
    .await
    .context("hello QUIC")?;
    assert_hello(&out, "Rust")?;

    let addr = udp_addr().await?;
    let out = run(
        [(command(rust("hello-web-server"), [&addr]), Addr::Udp(&addr))],
        command(rust("hello-web-client"), [format!("https://{addr}")]),
    )
    .await
    .context("hello WebTransport")?;
    assert_hello(&out, "Rust")?;

    for http in ["1.1", "2"] {
        let addr = tcp_addr().await?;
        let out = run(
            [(
                command(rust("hello-http-server"), [&addr]),
                Addr::Tcp(&addr),
            )],
            command(rust("hello-http-client"), ["--http", http, &addr]),
        )
        .await
        .with_context(|| format!("hello HTTP/{http}"))?;
        assert_hello(&out, "Rust")?;
    }

    {
        let backend_addr = tcp_addr().await?;
        let backend = spawn_server(
            command(rust("hello-tcp-server"), [&backend_addr]),
            Addr::Tcp(&backend_addr),
        )
        .await?;
        let addr = tcp_addr().await?;
        let proxy = spawn_server(
            command(rust("hello-http-tcp-proxy"), [&addr, &backend_addr]),
            Addr::Tcp(&addr),
        )
        .await?;
        let out = tokio::time::timeout(CLIENT_TIMEOUT, async {
            let mut stream = TcpStream::connect(&addr)
                .await
                .context("failed to connect to HTTP proxy")?;
            stream
                .write_all(b"GET /hello HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n")
                .await?;
            let mut out = String::default();
            stream.read_to_string(&mut out).await?;
            anyhow::Ok(out)
        })
        .await
        .context("HTTP proxy request timed out")?;
        let out = out?;
        ensure!(
            out.starts_with("HTTP/1.1 200") && out.ends_with(r#""hello from Rust""#),
            "unexpected HTTP proxy response:\n{out}"
        );
        stop_server(proxy).await?;
        stop_server(backend).await?;
    }

    let addr = tcp_addr().await?;
    let out = run(
        [(
            wasmtime(&addr, "hello-component-server", &[]),
            Addr::Tcp(&addr),
        )],
        command(rust("hello-tcp-client"), [&addr]),
    )
    .await
    .context("hello component")?;
    assert_hello(&out, "Rust")?;

    let backend_addr = tcp_addr().await?;
    let addr = tcp_addr().await?;
    let out = run(
        [
            (
                command(rust("hello-tcp-server"), [&backend_addr]),
                Addr::Tcp(&backend_addr),
            ),
            (
                wasmtime(&addr, "hello-component-tcp-proxy", &[&backend_addr]),
                Addr::Tcp(&addr),
            ),
        ],
        command(rust("hello-tcp-client"), [&addr]),
    )
    .await
    .context("hello component TCP proxy")?;
    assert_hello(&out, "Rust")?;

    let addr = tcp_addr().await?;
    let out = run(
        [(command(go("hello-server-tcp"), [&addr]), Addr::Tcp(&addr))],
        command(rust("hello-tcp-client"), [&addr]),
    )
    .await
    .context("hello Go server")?;
    assert_hello(&out, "Go")?;

    let addr = tcp_addr().await?;
    let out = run(
        [(command(rust("hello-tcp-server"), [&addr]), Addr::Tcp(&addr))],
        command(go("hello-client-tcp"), [&addr]),
    )
    .await
    .context("hello Go client")?;
    assert_hello(&out, "Rust")?;

    let addr = tcp_addr().await?;
    let out = run(
        [(command(go("hello-server-tcp"), [&addr]), Addr::Tcp(&addr))],
        command(go("hello-client-tcp"), [&addr]),
    )
    .await
    .context("hello Go")?;
    assert_hello(&out, "Go")?;

    let addr = tcp_addr().await?;
    let out = run(
        [(
            command(rust("streams-tcp-server"), [&addr]),
            Addr::Tcp(&addr),
        )],
        command(rust("streams-tcp-client"), [&addr]),
    )
    .await
    .context("streams TCP")?;
    assert_streams(&out)?;

    let addr = udp_addr().await?;
    let out = run(
        [(
            command(rust("streams-quic-server"), [&addr]),
            Addr::Udp(&addr),
        )],
        command(rust("streams-quic-client"), [&addr]),
    )
    .await
    .context("streams QUIC")?;
    assert_streams(&out)?;

    let addr = udp_addr().await?;
    let out = run(
        [(
            command(rust("streams-web-server"), [&addr]),
            Addr::Udp(&addr),
        )],
        command(rust("streams-web-client"), [format!("https://{addr}")]),
    )
    .await
    .context("streams WebTransport")?;
    assert_streams(&out)?;

    let addr = tcp_addr().await?;
    let out = run(
        [(command(go("streams-server-tcp"), [&addr]), Addr::Tcp(&addr))],
        command(rust("streams-tcp-client"), [&addr]),
    )
    .await
    .context("streams Go server")?;
    assert_streams(&out)?;

    let addr = tcp_addr().await?;
    let out = run(
        [(
            command(rust("streams-tcp-server"), [&addr]),
            Addr::Tcp(&addr),
        )],
        command(go("streams-client-tcp"), [&addr]),
    )
    .await
    .context("streams Go client")?;
    assert_streams(&out)?;

    let addr = tcp_addr().await?;
    let out = run(
        [(command(go("streams-server-tcp"), [&addr]), Addr::Tcp(&addr))],
        command(go("streams-client-tcp"), [&addr]),
    )
    .await
    .context("streams Go")?;
    assert_streams(&out)?;

    let addr = tcp_addr().await?;
    let out = run(
        [(
            command(rust("wasi-keyvalue-tcp-server"), [&addr]),
            Addr::Tcp(&addr),
        )],
        command(rust("wasi-keyvalue-tcp-client"), [&addr]),
    )
    .await
    .context("keyvalue TCP")?;
    assert_keyvalue(&out)?;

    let addr = udp_addr().await?;
    let out = run(
        [(
            command(rust("wasi-keyvalue-quic-server"), [&addr]),
            Addr::Udp(&addr),
        )],
        command(rust("wasi-keyvalue-quic-client"), [&addr]),
    )
    .await
    .context("keyvalue QUIC")?;
    assert_keyvalue(&out)?;

    let addr = tcp_addr().await?;
    let out = run(
        [(
            wasmtime(&addr, "wasi-keyvalue-component-server", &[]),
            Addr::Tcp(&addr),
        )],
        command(rust("wasi-keyvalue-tcp-client"), [&addr]),
    )
    .await
    .context("keyvalue component")?;
    assert_keyvalue(&out)?;

    let addr = tcp_addr().await?;
    let out = run(
        [(
            command(go("wasi-keyvalue-tcp-server"), [&addr]),
            Addr::Tcp(&addr),
        )],
        command(rust("wasi-keyvalue-tcp-client"), [&addr]),
    )
    .await
    .context("keyvalue Go server")?;
    assert_keyvalue(&out)?;

    let addr = tcp_addr().await?;
    let out = run(
        [(
            command(rust("wasi-keyvalue-tcp-server"), [&addr]),
            Addr::Tcp(&addr),
        )],
        command(go("wasi-keyvalue-tcp-client"), [&addr]),
    )
    .await
    .context("keyvalue Go client")?;
    assert_keyvalue(&out)?;

    let addr = tcp_addr().await?;
    let out = run(
        [(
            wasmtime(&addr, "wasi-keyvalue-component-server", &[]),
            Addr::Tcp(&addr),
        )],
        command(go("wasi-keyvalue-tcp-client"), [&addr]),
    )
    .await
    .context("keyvalue component Go client")?;
    assert_keyvalue(&out)?;

    let sock = tempdir().context("failed to create temporary directory")?;
    let sock = sock.path().join("keyvalue.sock");
    let server = spawn_server(
        command(rust("wasi-keyvalue-unix-server"), [&sock]),
        Addr::Unix(&sock),
    )
    .await
    .context("keyvalue Unix server")?;
    stop_server(server).await?;

    let addr = udp_addr().await?;
    let server = spawn_server(
        command(rust("wasi-keyvalue-web-server"), [&addr]),
        Addr::Udp(&addr),
    )
    .await
    .context("keyvalue WebTransport server")?;
    stop_server(server).await?;

    let addr = tcp_addr().await?;
    let server = spawn_server(
        wasmtime(&addr, "resources-component-server", &[]),
        Addr::Tcp(&addr),
    )
    .await
    .context("resources component")?;
    stop_server(server).await?;

    Ok(())
}
