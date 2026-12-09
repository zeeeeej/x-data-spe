use crate::{client, model::Receipt};
use anyhow::{bail, Context, Result};
use axum::body::Bytes;
use futures_util::{Stream, StreamExt};
use std::{io, time::Duration};
use tokio::{sync::watch, time::Instant};

pub(crate) const IDLE_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone, Copy)]
struct Timeouts {
    idle: Duration,
    receipt: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            idle: IDLE_TIMEOUT,
            receipt: Duration::from_secs(300),
        }
    }
}

#[derive(Clone, Copy)]
struct Activity {
    sent: u64,
    at: Instant,
}

pub(crate) async fn send(
    request: reqwest::RequestBuilder,
    source: impl Stream<Item = io::Result<Bytes>> + Send + 'static,
    size: u64,
    progress: client::Progress,
) -> Result<Receipt> {
    send_with_timeouts(request, source, size, progress, Timeouts::default()).await
}

async fn send_with_timeouts(
    request: reqwest::RequestBuilder,
    source: impl Stream<Item = io::Result<Bytes>> + Send + 'static,
    size: u64,
    progress: client::Progress,
    timeouts: Timeouts,
) -> Result<Receipt> {
    let (updates, mut activity) = watch::channel(Activity {
        sent: 0,
        at: Instant::now(),
    });
    progress(
        0,
        size,
        if size == 0 {
            "verifying"
        } else {
            "transferring"
        },
    );
    let mut sent = 0u64;
    let body = source.map(move |chunk| {
        let chunk = chunk?;
        if !chunk.is_empty() {
            sent = sent
                .checked_add(chunk.len() as u64)
                .filter(|sent| *sent <= size)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "source file grew while uploading",
                    )
                })?;
            // This measures bytes consumed by the HTTP body, not an acknowledgement
            // from the peer. Only the validated receipt marks the task completed.
            updates.send_replace(Activity {
                sent,
                at: Instant::now(),
            });
            progress(
                sent,
                size,
                if sent == size {
                    "verifying"
                } else {
                    "transferring"
                },
            );
        }
        Ok::<_, io::Error>(chunk)
    });
    let response = async {
        let response = request
            .body(reqwest::Body::wrap_stream(body))
            .send()
            .await
            .context("upload request failed")?;
        client::json::<Receipt>(response).await
    };
    tokio::pin!(response);
    loop {
        let latest = *activity.borrow_and_update();
        let awaiting_receipt = latest.sent == size;
        let deadline = latest.at
            + if awaiting_receipt {
                timeouts.receipt
            } else {
                timeouts.idle
            };
        tokio::select! {
            biased;
            result = &mut response => return result,
            // Ignore channel closure after the body is consumed. Keep bounding
            // the complete response, including a missing/trickling receipt body.
            Ok(()) = activity.changed() => {},
            _ = tokio::time::sleep_until(deadline) => {
                if awaiting_receipt {
                    bail!("upload confirmation timed out after {} seconds; the peer may have saved the file; check its destination before retrying", timeouts.receipt.as_secs_f64());
                }
                bail!("upload stalled: no file data sent for {} seconds ({}/{} bytes); check the connection and receiving device", timeouts.idle.as_secs_f64(), latest.sent, size);
            }
        }
    }
}

#[cfg(test)]
mod tests;
