use std::{path::PathBuf, sync::Arc, time::Duration};
use x_dota_spe_core::{client, model::*, Engine};

fn fixture() -> tempfile::TempDir {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-data");
    std::fs::create_dir_all(&base).unwrap();
    tempfile::tempdir_in(base).unwrap()
}

async fn pair(a: &Arc<Engine>, b: &Arc<Engine>, address: &str) {
    let initiator = a.clone();
    let address = address.to_string();
    let fingerprint = b.store.load().unwrap().identity.fingerprint;
    let attempt = tokio::spawn(async move { initiator.pair(&address, &fingerprint).await });
    for _ in 0..100 {
        let pending = b.store.load().unwrap().pending;
        if let Some(request) = pending.first() {
            b.store
                .approve(&request.id, &a.store.load().unwrap().identity.fingerprint)
                .unwrap();
            attempt.await.unwrap().unwrap();
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    attempt.abort();
    panic!("pairing request never arrived");
}

async fn finish(engine: &Arc<Engine>, id: &str) -> TransferTask {
    for _ in 0..400 {
        if let Some(task) = engine
            .snapshot()
            .await
            .unwrap()
            .tasks
            .into_iter()
            .find(|t| t.id == id)
        {
            if ["completed", "failed", "cancelled"].contains(&task.state.as_str()) {
                return task;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("transfer did not settle");
}

#[tokio::test]
async fn real_tls_pair_browse_transfer_conflict_and_revoke() {
    let root = fixture();
    let a = Engine::open(root.path().join("a"), "A").unwrap();
    let b = Engine::open(root.path().join("b"), "B").unwrap();
    let share_dir = root.path().join("shared");
    std::fs::create_dir(&share_dir).unwrap();
    std::fs::write(share_dir.join("空文件.txt"), b"").unwrap();
    std::fs::write(share_dir.join("hello world.txt"), b"hello over TLS").unwrap();
    let share = b
        .store
        .add_share(share_dir.to_str().unwrap(), "Test", true)
        .unwrap();
    let port = b.start("127.0.0.1:0").await.unwrap();
    let address = format!("127.0.0.1:{port}");
    let id = b.store.load().unwrap().identity.id;
    let inspected = client::inspect(&a.store, &address).await.unwrap();
    assert_eq!(inspected.identity.id, id);
    assert!(a.pair(&address, &"0".repeat(64)).await.is_err());

    // Certificate possession alone must never authorize file access.
    let client = x_dota_spe_core::tls::client(&a.store.load().unwrap(), &id).unwrap();
    assert_eq!(
        client
            .get(format!("https://{address}/v1/shares"))
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    pair(&a, &b, &address).await;
    assert_eq!(a.shares(&id).await.unwrap().len(), 1);
    assert_eq!(a.list(&id, &share.share.id, "").await.unwrap().len(), 2);
    assert!(a.list(&id, &share.share.id, "../a").await.is_err());

    let output = root.path().join("download.txt");
    let task = a
        .enqueue(TransferRequest {
            peer_id: id.clone(),
            share_id: share.share.id.clone(),
            remote_path: "hello world.txt".into(),
            local_path: output.to_str().unwrap().into(),
            direction: "download".into(),
        })
        .unwrap();
    assert_eq!(finish(&a, &task).await.state, "completed");
    assert_eq!(std::fs::read(output).unwrap(), b"hello over TLS");

    let input = root.path().join("input.bin");
    std::fs::write(&input, vec![42; 1024 * 1024 + 17]).unwrap();
    let request = TransferRequest {
        peer_id: id.clone(),
        share_id: share.share.id.clone(),
        remote_path: "上传.bin".into(),
        local_path: input.to_str().unwrap().into(),
        direction: "upload".into(),
    };
    let task = a.enqueue(request.clone()).unwrap();
    assert_eq!(finish(&a, &task).await.state, "completed");
    assert_eq!(
        std::fs::read(share_dir.join("上传.bin")).unwrap(),
        std::fs::read(&input).unwrap()
    );
    let conflict = a.enqueue(request.clone()).unwrap();
    assert_eq!(finish(&a, &conflict).await.state, "failed");
    b.store.set_share_writable(&share.share.id, false).unwrap();
    let readonly = a
        .enqueue(TransferRequest {
            remote_path: "readonly.bin".into(),
            ..request
        })
        .unwrap();
    assert_eq!(finish(&a, &readonly).await.state, "failed");
    assert!(!share_dir.join("readonly.bin").exists());
    assert!(std::fs::read_dir(&share_dir).unwrap().all(|p| !p
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".x-dota-spe-")));

    b.unpair(&a.store.load().unwrap().identity.id).unwrap();
    assert!(a.shares(&id).await.is_err());
    a.stop().await;
    b.stop().await;
}

#[tokio::test]
async fn service_lock_and_identity_survive_reopen() {
    let root = fixture();
    let a = Engine::open(root.path().join("a"), "A").unwrap();
    let b = Engine::open(root.path().join("a"), "Ignored name").unwrap();
    assert_eq!(
        a.store.load().unwrap().identity.id,
        b.store.load().unwrap().identity.id
    );
    a.start("127.0.0.1:0").await.unwrap();
    assert!(b.start("127.0.0.1:0").await.is_err());
    a.stop().await;
    b.start("127.0.0.1:0").await.unwrap();
    b.stop().await;
}

#[tokio::test]
async fn rejection_does_not_persist_trust() {
    let root = fixture();
    let a = Engine::open(root.path().join("a"), "A").unwrap();
    let b = Engine::open(root.path().join("b"), "B").unwrap();
    let port = b.start("127.0.0.1:0").await.unwrap();
    let fp = b.store.load().unwrap().identity.fingerprint;
    let initiator = a.clone();
    let attempt =
        tokio::spawn(async move { initiator.pair(&format!("127.0.0.1:{port}"), &fp).await });
    for _ in 0..100 {
        if let Some(request) = b.store.load().unwrap().pending.first() {
            b.store.reject(&request.id).unwrap();
            assert!(attempt.await.unwrap().is_err());
            assert!(a.store.load().unwrap().peers.is_empty());
            b.stop().await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    attempt.abort();
    b.stop().await;
    panic!("pairing request never arrived");
}

#[tokio::test]
async fn corrupted_and_interrupted_uploads_leave_no_files() {
    use futures_util::StreamExt;
    let root = fixture();
    let a = Engine::open(root.path().join("a"), "A").unwrap();
    let b = Engine::open(root.path().join("b"), "B").unwrap();
    let share_dir = root.path().join("shared");
    std::fs::create_dir(&share_dir).unwrap();
    let share = b
        .store
        .add_share(share_dir.to_str().unwrap(), "Test", true)
        .unwrap();
    let port = b.start("127.0.0.1:0").await.unwrap();
    let address = format!("127.0.0.1:{port}");
    pair(&a, &b, &address).await;
    let client = x_dota_spe_core::tls::client(
        &a.store.load().unwrap(),
        &b.store.load().unwrap().identity.id,
    )
    .unwrap();
    let url = format!("https://{address}/v1/shares/{}/file", share.share.id);
    let result = client
        .put(&url)
        .query(&[("path", "corrupt.bin")])
        .header("content-length", 3)
        .header("x-dota-sha256", "0".repeat(64))
        .body("bad")
        .send()
        .await
        .unwrap();
    assert!(!result.status().is_success());
    assert_eq!(std::fs::read_dir(&share_dir).unwrap().count(), 0);

    let stream = futures_util::stream::once(async { Ok::<_, std::io::Error>(vec![1u8; 1024]) })
        .chain(futures_util::stream::pending());
    let sending = tokio::spawn(async move {
        client
            .put(&url)
            .query(&[("path", "interrupted.bin")])
            .header("content-length", 4096)
            .header("x-dota-sha256", "0".repeat(64))
            .body(reqwest::Body::wrap_stream(stream))
            .send()
            .await
    });
    let mut partial_created = false;
    for _ in 0..100 {
        if std::fs::read_dir(&share_dir).unwrap().count() > 0 {
            partial_created = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(partial_created, "upload never reached the receiver");
    sending.abort();
    let _ = sending.await;
    for _ in 0..100 {
        if std::fs::read_dir(&share_dir).unwrap().count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(std::fs::read_dir(&share_dir).unwrap().count(), 0);
    a.stop().await;
    b.stop().await;
}

#[tokio::test]
#[ignore = "real-time regression: pause an upload for 35 seconds"]
async fn upload_resumes_after_thirty_second_receive_gap() {
    use futures_util::StreamExt;
    use sha2::{Digest, Sha256};
    let root = fixture();
    let a = Engine::open(root.path().join("a"), "A").unwrap();
    let b = Engine::open(root.path().join("b"), "B").unwrap();
    let shared = root.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    let share = b
        .store
        .add_share(shared.to_str().unwrap(), "Receive", true)
        .unwrap();
    let port = b.start("127.0.0.1:0").await.unwrap();
    let address = format!("127.0.0.1:{port}");
    pair(&a, &b, &address).await;
    let client = x_dota_spe_core::tls::client(
        &a.store.load().unwrap(),
        &b.store.load().unwrap().identity.id,
    )
    .unwrap();
    let source = futures_util::stream::once(async { Ok::<_, std::io::Error>(vec![b'a']) }).chain(
        futures_util::stream::once(async {
            tokio::time::sleep(Duration::from_secs(35)).await;
            Ok::<_, std::io::Error>(vec![b'b', b'c'])
        }),
    );
    let response = client
        .put(format!(
            "https://{address}/v1/shares/{}/file",
            share.share.id
        ))
        .query(&[("path", "paused.bin")])
        .header("content-length", 3)
        .header("x-dota-sha256", hex::encode(Sha256::digest(b"abc")))
        .body(reqwest::Body::wrap_stream(source))
        .timeout(Duration::from_secs(45))
        .send()
        .await
        .unwrap();
    let status = response.status();
    let receipt = response.text().await.unwrap();
    a.stop().await;
    b.stop().await;
    assert!(status.is_success(), "{status}: {receipt}");
    assert_eq!(std::fs::read(shared.join("paused.bin")).unwrap(), b"abc");
}

#[tokio::test]
#[ignore = "real-time regression: wait for the 60-second receive idle timeout"]
async fn upload_receive_timeout_cleans_partial_file() {
    use futures_util::StreamExt;
    let root = fixture();
    let a = Engine::open(root.path().join("a"), "A").unwrap();
    let b = Engine::open(root.path().join("b"), "B").unwrap();
    let shared = root.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    let share = b
        .store
        .add_share(shared.to_str().unwrap(), "Receive", true)
        .unwrap();
    let port = b.start("127.0.0.1:0").await.unwrap();
    let address = format!("127.0.0.1:{port}");
    pair(&a, &b, &address).await;
    let client = x_dota_spe_core::tls::client(
        &a.store.load().unwrap(),
        &b.store.load().unwrap().identity.id,
    )
    .unwrap();
    let source = futures_util::stream::once(async { Ok::<_, std::io::Error>(vec![b'a']) })
        .chain(futures_util::stream::pending());
    let response = client
        .put(format!(
            "https://{address}/v1/shares/{}/file",
            share.share.id
        ))
        .query(&[("path", "stalled.bin")])
        .header("content-length", 3)
        .header("x-dota-sha256", "0".repeat(64))
        .body(reqwest::Body::wrap_stream(source))
        .timeout(Duration::from_secs(75))
        .send()
        .await
        .unwrap();
    let status = response.status();
    let error = response.text().await.unwrap();
    a.stop().await;
    b.stop().await;
    assert_eq!(status, reqwest::StatusCode::REQUEST_TIMEOUT, "{error}");
    assert!(error.contains("1/3 bytes"), "{error}");
    assert_eq!(std::fs::read_dir(shared).unwrap().count(), 0);
}

#[tokio::test]
#[ignore = "manual large-file acceptance: requires >10 GiB free disk space"]
async fn transfers_more_than_four_gibibytes() {
    let root = fixture();
    let a = Engine::open(root.path().join("a"), "A").unwrap();
    let b = Engine::open(root.path().join("b"), "B").unwrap();
    let share_dir = root.path().join("shared");
    std::fs::create_dir(&share_dir).unwrap();
    let source = share_dir.join("large.bin");
    std::fs::File::create(&source)
        .unwrap()
        .set_len(4 * 1024 * 1024 * 1024 + 17)
        .unwrap();
    let share = b
        .store
        .add_share(share_dir.to_str().unwrap(), "Large", false)
        .unwrap();
    let port = b.start("127.0.0.1:0").await.unwrap();
    pair(&a, &b, &format!("127.0.0.1:{port}")).await;
    let output = root.path().join("large-download.bin");
    let id = b.store.load().unwrap().identity.id;
    let task = a
        .enqueue(TransferRequest {
            peer_id: id,
            share_id: share.share.id,
            remote_path: "large.bin".into(),
            local_path: output.to_str().unwrap().into(),
            direction: "download".into(),
        })
        .unwrap();
    tokio::time::timeout(Duration::from_secs(1800), async {
        loop {
            let snapshot = a.snapshot().await.unwrap();
            let task = snapshot.tasks.iter().find(|t| t.id == task).unwrap();
            if task.state == "completed" {
                break;
            }
            assert_ne!(task.state, "failed", "{:?}", task.error);
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        std::fs::metadata(output).unwrap().len(),
        4 * 1024 * 1024 * 1024 + 17
    );
    a.stop().await;
    b.stop().await;
}
