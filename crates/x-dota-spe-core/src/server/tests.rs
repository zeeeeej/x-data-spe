use super::*;

#[tokio::test]
async fn receive_timeout_reports_status_and_partial_byte_count() {
    let mut stream = futures_util::stream::pending();
    let error = next_upload_chunk(&mut stream, 1024, 3072, Duration::from_millis(30))
        .await
        .err()
        .unwrap();
    assert_eq!(error.0, StatusCode::REQUEST_TIMEOUT);
    assert!(error.1.contains("1024/3072 bytes"), "{}", error.1);
    assert!(error.1.contains("no data received"), "{}", error.1);
}

#[tokio::test]
async fn empty_chunks_do_not_extend_the_receive_deadline() {
    let mut stream = futures_util::stream::repeat_with(|| Ok(Bytes::new()));
    let result = tokio::time::timeout(
        Duration::from_secs(1),
        next_upload_chunk(&mut stream, 1, 3, Duration::from_millis(30)),
    )
    .await
    .unwrap();
    assert_eq!(result.err().unwrap().0, StatusCode::REQUEST_TIMEOUT);
}

#[tokio::test]
async fn receiving_data_resets_idle_deadline() {
    let source = futures_util::stream::unfold(0, |index| async move {
        if index == 6 {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        Some((Ok(Bytes::from_static(b"x")), index + 1))
    });
    let mut stream = Box::pin(source);
    let mut received = 0;
    while let Some(chunk) = next_upload_chunk(&mut stream, received, 6, Duration::from_millis(200))
        .await
        .unwrap()
    {
        received += chunk.len() as u64;
    }
    assert_eq!(received, 6);
}
