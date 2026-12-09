use super::*;
use crate::{config::Store, tls};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

enum Reply {
    Receipt(Duration),
    NoHeaders,
    NoBody,
    NoReading,
    Reject,
}

struct Peer {
    _root: tempfile::TempDir,
    client: reqwest::Client,
    url: String,
    received: Arc<AtomicU64>,
    headers_received: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Peer {
    async fn start(reply: Reply) -> Self {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-data");
        std::fs::create_dir_all(&base).unwrap();
        let root = tempfile::tempdir_in(base).unwrap();
        let sender = Store::open(root.path().join("sender"), "Sender")
            .unwrap()
            .load()
            .unwrap();
        let receiver = Store::open(root.path().join("receiver"), "Receiver")
            .unwrap()
            .load()
            .unwrap();
        // Exercise the real upload client, TLS 1.3, peer pin and client certificate.
        let client = tls::upload_client(&sender, &receiver.identity.fingerprint).unwrap();
        let acceptor =
            tokio_rustls::TlsAcceptor::from(Arc::new(tls::server_config(&receiver).unwrap()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("https://{}/upload", listener.local_addr().unwrap());
        let received = Arc::new(AtomicU64::new(0));
        let headers_received = Arc::new(AtomicBool::new(false));
        let bytes = received.clone();
        let headers_seen = headers_received.clone();
        let task = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut socket = acceptor.accept(socket).await.unwrap();
            let mut header = Vec::new();
            let mut buffer = [0u8; 8192];
            let start = loop {
                let count = socket.read(&mut buffer).await.unwrap_or(0);
                if count == 0 {
                    return;
                }
                header.extend_from_slice(&buffer[..count]);
                if let Some(index) = header.windows(4).position(|b| b == b"\r\n\r\n") {
                    break index + 4;
                }
                assert!(header.len() < 16 * 1024);
            };
            headers_seen.store(true, Ordering::SeqCst);
            if matches!(reply, Reply::Reject) {
                let body = r#"{"error":"share is read-only"}"#;
                let response = format!("HTTP/1.1 403 Forbidden\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(response.as_bytes()).await;
                return;
            }
            if matches!(reply, Reply::NoReading) {
                std::future::pending::<()>().await;
            }
            let text = String::from_utf8_lossy(&header[..start]);
            let size: u64 = text
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse().unwrap())
                })
                .unwrap();
            let mut count = (header.len() - start) as u64;
            bytes.store(count, Ordering::SeqCst);
            while count < size {
                let next = socket.read(&mut buffer).await.unwrap_or(0);
                if next == 0 {
                    return;
                }
                count += next as u64;
                bytes.store(count, Ordering::SeqCst);
            }
            match reply {
                Reply::Receipt(delay) => tokio::time::sleep(delay).await,
                Reply::NoHeaders => std::future::pending::<()>().await,
                Reply::NoBody => {
                    let _ = socket
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n")
                        .await;
                    std::future::pending::<()>().await;
                }
                _ => unreachable!(),
            }
            let body = serde_json::to_string(&Receipt {
                size,
                sha256: "0".repeat(64),
            })
            .unwrap();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        });
        Self {
            _root: root,
            client,
            url,
            received,
            headers_received,
            task,
        }
    }

    fn request(&self, size: u64) -> reqwest::RequestBuilder {
        self.client.put(&self.url).header("content-length", size)
    }
}

fn chunks(count: usize, delay: Duration) -> impl Stream<Item = io::Result<Bytes>> + Send + 'static {
    futures_util::stream::unfold(0, move |index| async move {
        if index == count {
            return None;
        }
        tokio::time::sleep(delay).await;
        Some((Ok(Bytes::from(vec![42; 8192])), index + 1))
    })
}

fn limits() -> Timeouts {
    Timeouts {
        idle: Duration::from_millis(500),
        receipt: Duration::from_millis(1500),
    }
}

fn progress() -> client::Progress {
    Arc::new(|_, _, _| {})
}

#[tokio::test]
async fn progressing_upload_and_delayed_confirmation_outlive_idle_deadline() {
    let peer = Peer::start(Reply::Receipt(Duration::from_millis(750))).await;
    let size = 8 * 8192;
    let states = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = states.clone();
    let progress: client::Progress =
        Arc::new(move |_, _, state| seen.lock().unwrap().push(state.to_owned()));
    let now = Instant::now();
    let receipt = send_with_timeouts(
        peer.request(size),
        chunks(8, Duration::from_millis(150)),
        size,
        progress,
        limits(),
    )
    .await
    .unwrap();
    assert!(now.elapsed() > limits().idle * 3);
    assert_eq!(receipt.size, size);
    assert_eq!(peer.received.load(Ordering::SeqCst), size);
    assert_eq!(states.lock().unwrap().last().unwrap(), "verifying");
}

#[tokio::test]
async fn stalled_file_reader_times_out_after_progress() {
    let peer = Peer::start(Reply::Receipt(Duration::ZERO)).await;
    let source = chunks(1, Duration::ZERO).chain(futures_util::stream::pending());
    let error = send_with_timeouts(peer.request(16384), source, 16384, progress(), limits())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("upload stalled"), "{error:#}");
    assert_eq!(peer.received.load(Ordering::SeqCst), 8192);
}

#[tokio::test]
async fn receiver_that_stops_reading_cannot_hang_upload() {
    let peer = Peer::start(Reply::NoReading).await;
    let count = 32768;
    // 256 MiB virtual input exceeds socket/HTTP buffers; memory stays bounded.
    let source =
        futures_util::stream::iter((0..count).map(|_| Ok(Bytes::from_static(&[42; 8192]))));
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        send_with_timeouts(
            peer.request(count * 8192),
            source,
            count * 8192,
            progress(),
            limits(),
        ),
    )
    .await
    .unwrap();
    assert!(result.unwrap_err().to_string().contains("upload stalled"));
}

#[tokio::test]
async fn confirmation_timeout_bounds_headers_and_receipt_body() {
    for reply in [Reply::NoHeaders, Reply::NoBody] {
        let peer = Peer::start(reply).await;
        let error = send_with_timeouts(
            peer.request(8192),
            chunks(1, Duration::ZERO),
            8192,
            progress(),
            limits(),
        )
        .await
        .unwrap_err();
        assert!(
            error.to_string().contains("upload confirmation timed out"),
            "{error:#}"
        );
        assert_eq!(peer.received.load(Ordering::SeqCst), 8192);
    }
}

#[tokio::test]
async fn empty_file_and_early_rejection_return_without_waiting_for_idle_timeout() {
    let peer = Peer::start(Reply::Receipt(Duration::ZERO)).await;
    let receipt = send_with_timeouts(
        peer.request(0),
        futures_util::stream::empty(),
        0,
        progress(),
        limits(),
    )
    .await
    .unwrap();
    assert_eq!(receipt.size, 0);
    let peer = Peer::start(Reply::Reject).await;
    let error = send_with_timeouts(
        peer.request(8192),
        futures_util::stream::pending(),
        8192,
        progress(),
        limits(),
    )
    .await
    .unwrap_err();
    assert!(
        error.to_string().contains("share is read-only"),
        "{error:#}"
    );
}

#[tokio::test]
async fn waiting_for_confirmation_can_be_cancelled() {
    let peer = Peer::start(Reply::NoHeaders).await;
    let request = peer.request(0);
    let task = tokio::spawn(send(request, futures_util::stream::empty(), 0, progress()));
    tokio::time::timeout(Duration::from_secs(5), async {
        while !peer.headers_received.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
}

#[tokio::test]
#[ignore = "real-time regression: upload runs for more than 300 seconds"]
async fn upload_can_run_longer_than_five_minutes() {
    let peer = Peer::start(Reply::Receipt(Duration::ZERO)).await;
    let size = 153 * 8192;
    let now = Instant::now();
    let receipt = tokio::time::timeout(
        Duration::from_secs(360),
        send(
            peer.request(size),
            chunks(153, Duration::from_secs(2)),
            size,
            progress(),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(now.elapsed() > Duration::from_secs(300));
    assert_eq!(receipt.size, size);
    assert_eq!(peer.received.load(Ordering::SeqCst), size);
}
