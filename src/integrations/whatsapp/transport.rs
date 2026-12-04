use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use tokio::net::TcpStream;
use whatsapp_rust::transport::{
    Connector, Transport, TransportEvent, TransportFactory, default_tls_connector, from_websocket,
};
use whatsapp_rust::wacore::net::{WHATSAPP_WEB_ORIGIN, WHATSAPP_WEB_WS_URL};

pub const HEAD_START: Duration = Duration::from_millis(250);

pub fn interleave(addrs: Vec<SocketAddr>) -> Vec<SocketAddr> {
    let mut prefer_v6 = addrs.first().is_some_and(SocketAddr::is_ipv6);
    let mut v6 = VecDeque::new();
    let mut v4 = VecDeque::new();
    for addr in addrs {
        if addr.is_ipv6() {
            v6.push_back(addr);
        } else {
            v4.push_back(addr);
        }
    }
    let mut ordered = Vec::with_capacity(v6.len() + v4.len());
    loop {
        let next = if prefer_v6 {
            v6.pop_front().or_else(|| v4.pop_front())
        } else {
            v4.pop_front().or_else(|| v6.pop_front())
        };
        let Some(addr) = next else {
            return ordered;
        };
        ordered.push(addr);
        prefer_v6 = !prefer_v6;
    }
}

pub async fn dial(addrs: Vec<SocketAddr>) -> std::io::Result<(TcpStream, SocketAddr)> {
    race(addrs, HEAD_START, |addr| async move {
        TcpStream::connect(addr).await
    })
    .await
}

#[derive(Default)]
struct Attempts(Vec<tokio::task::JoinHandle<()>>);

impl Attempts {
    fn start(&mut self, handle: tokio::task::JoinHandle<()>) {
        self.0.push(handle);
    }
}

impl Drop for Attempts {
    fn drop(&mut self) {
        for handle in &self.0 {
            handle.abort();
        }
    }
}

async fn race<A, T, F, Fut>(addrs: Vec<A>, head_start: Duration, open: F) -> std::io::Result<(T, A)>
where
    A: Copy + Send + std::fmt::Display + 'static,
    T: Send + 'static,
    F: Fn(A) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = std::io::Result<T>> + Send + 'static,
{
    let (answers, mut answered) =
        tokio::sync::mpsc::channel::<(A, std::io::Result<T>)>(addrs.len().max(1));
    let open = Arc::new(open);
    let mut remaining = addrs.into_iter();
    let mut running = Attempts::default();
    let mut failures: Vec<String> = Vec::new();
    let mut last_kind = std::io::ErrorKind::Other;
    let mut in_flight = 0usize;
    let mut exhausted = false;
    let mut next_start = tokio::time::Instant::now();

    loop {
        while !exhausted && tokio::time::Instant::now() >= next_start {
            let Some(addr) = remaining.next() else {
                exhausted = true;
                break;
            };
            in_flight += 1;
            next_start = tokio::time::Instant::now() + head_start;
            let answers = answers.clone();
            let open = Arc::clone(&open);
            running.start(tokio::spawn(async move {
                let result = open(addr).await;
                let _ = answers.send((addr, result)).await;
            }));
        }
        if in_flight == 0 {
            if exhausted {
                return Err(no_address_answered(&failures, last_kind));
            }
            next_start = tokio::time::Instant::now();
            continue;
        }
        tokio::select! {
            biased;
            answer = answered.recv() => match answer {
                Some((addr, Ok(value))) => {
                    log::debug!("connected to {addr}");
                    return Ok((value, addr));
                }
                Some((addr, Err(error))) => {
                    log::info!("could not connect to {addr}: {error}");
                    last_kind = error.kind();
                    failures.push(format!("{addr}: {error}"));
                    in_flight -= 1;
                    next_start = tokio::time::Instant::now();
                }
                None => in_flight = 0,
            },
            _ = tokio::time::sleep_until(next_start) => {}
        }
    }
}

fn no_address_answered(failures: &[String], kind: std::io::ErrorKind) -> std::io::Error {
    if failures.is_empty() {
        return std::io::Error::new(kind, "the host resolved to no address");
    }
    std::io::Error::new(
        kind,
        format!("no address answered: {}", failures.join("; ")),
    )
}

pub struct HappyEyeballsTransportFactory {
    url: String,
    connector: OnceLock<Connector>,
}

impl HappyEyeballsTransportFactory {
    pub fn new() -> Self {
        Self {
            url: WHATSAPP_WEB_WS_URL.to_owned(),
            connector: OnceLock::new(),
        }
    }
}

impl Default for HappyEyeballsTransportFactory {
    fn default() -> Self {
        Self::new()
    }
}

#[whatsapp_rust::async_trait]
impl TransportFactory for HappyEyeballsTransportFactory {
    async fn create_transport(&self) -> Result<Link, Box<dyn std::error::Error + Send + Sync>> {
        self.dial().await.map_err(Into::into)
    }
}

impl HappyEyeballsTransportFactory {
    async fn dial(&self) -> Result<Link, anyhow::Error> {
        let uri: http::Uri = self.url.parse()?;
        let host = uri.host().unwrap_or("web.whatsapp.com").to_owned();
        let port = uri.port_u16().unwrap_or(443);
        let addrs = interleave(
            tokio::net::lookup_host((host.as_str(), port))
                .await
                .map_err(|error| anyhow::anyhow!("Could not resolve {host}: {error}"))?
                .collect(),
        );
        if addrs.is_empty() {
            anyhow::bail!("{host} resolved to no address");
        }
        let (stream, addr) = dial(addrs)
            .await
            .map_err(|error| anyhow::anyhow!("Could not reach {host}: {error}"))?;
        websocket(&self.connector, uri, &host, stream, &format!("to {addr}")).await
    }
}

pub type Link = (
    Arc<dyn Transport>,
    whatsapp_rust::async_channel::Receiver<TransportEvent>,
);

pub async fn websocket(
    connector: &OnceLock<Connector>,
    uri: http::Uri,
    host: &str,
    stream: TcpStream,
    via: &str,
) -> Result<Link, anyhow::Error> {
    let stream = connector
        .get_or_init(default_tls_connector)
        .wrap(host, stream)
        .await
        .map_err(|error| {
            log::warn!("TLS {via} failed: {error}");
            anyhow::anyhow!("TLS {via} failed: {error}")
        })?;
    let (ws, _) = tokio_websockets::ClientBuilder::from_uri(uri)
        .add_header(
            http::header::ORIGIN,
            http::HeaderValue::from_static(WHATSAPP_WEB_ORIGIN),
        )?
        .connect_on(stream)
        .await
        .map_err(|error| {
            log::warn!("WebSocket connect {via} failed: {error}");
            anyhow::anyhow!("WebSocket connect {via} failed: {error}")
        })?;
    Ok(from_websocket(ws))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::time::Instant;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn v6(port: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port)
    }

    fn v4(port: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
    }

    #[test]
    fn interleaves_the_families() {
        let (v6a, v6b, v4a) = (v6(1), v6(2), v4(3));
        assert_eq!(interleave(vec![v6a, v6b, v4a]), vec![v6a, v4a, v6b]);
        assert_eq!(interleave(vec![v4a, v6a, v6b]), vec![v4a, v6a, v6b]);
        assert_eq!(interleave(vec![v6a, v6b]), vec![v6a, v6b]);
        assert_eq!(interleave(vec![v4a]), vec![v4a]);
        assert!(interleave(Vec::new()).is_empty());
    }

    #[tokio::test]
    async fn dials_the_next_address_when_the_first_refuses() {
        let live = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let live_addr = live.local_addr().unwrap();
        let dead_addr = {
            let dead = TcpListener::bind("127.0.0.1:0").await.unwrap();
            dead.local_addr().unwrap()
        };

        let (mut stream, addr) = dial(vec![dead_addr, live_addr]).await.unwrap();

        assert_eq!(addr, live_addr);
        let (mut peer, _) = live.accept().await.unwrap();
        stream.write_all(b"ping").await.unwrap();
        let mut buf = [0u8; 4];
        peer.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"ping");
    }

    #[tokio::test]
    async fn starts_the_next_address_before_the_first_gives_up() {
        let slow = v6(1);
        let fast = v4(2);
        let started = Instant::now();

        let (value, addr) = race(vec![slow, fast], HEAD_START, move |addr| async move {
            if addr == slow {
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
            Ok(addr)
        })
        .await
        .unwrap();

        assert_eq!(addr, fast);
        assert_eq!(value, fast);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the second address waited for the first instead of racing it"
        );
    }

    #[tokio::test]
    async fn names_every_address_it_tried_when_none_answers() {
        let (first, second) = (v6(1), v4(2));

        let error = race(vec![first, second], HEAD_START, move |addr| async move {
            Err::<SocketAddr, _>(std::io::Error::new(
                std::io::ErrorKind::ConnectionRefused,
                format!("refused {addr}"),
            ))
        })
        .await
        .unwrap_err();

        let message = error.to_string();
        assert!(message.contains(&first.to_string()), "{message}");
        assert!(message.contains(&second.to_string()), "{message}");
        assert_eq!(error.kind(), std::io::ErrorKind::ConnectionRefused);
    }
}
