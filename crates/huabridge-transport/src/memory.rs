//! In-memory link used by tests and the simulator.
//!
//! Port of `InMemoryHuaweiTransport` (`macos/Tests/HuaweiFitCLITests/Support/MockWatch.swift`):
//! writes are queued for the peer, optionally split into chunks that become readable after a
//! per-chunk delay, so a slow RFCOMM link can be simulated deterministically under
//! `tokio::time::pause`. [`MemoryLinkConfig::drop_after`] adds the "watch vanished mid-file"
//! fault the simulator scenarios need.
//!
//! The link carries raw bytes only; framing and replies are the caller's job.

use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::{Transport, TransportError};

/// Shape of a simulated link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryLinkConfig {
    /// Split every write into chunks of this many bytes. `None` keeps each write whole.
    pub chunk_size: Option<usize>,
    /// Time between two chunks of the same write. Chunks of one write are never reordered.
    pub chunk_delay: Duration,
    /// Bytes the first (client) end may write before the link drops in both directions.
    ///
    /// Writes up to the budget are delivered; the write that crosses it forwards the remaining
    /// bytes and then fails with [`TransportError::Closed`], as a watch that vanished mid-file
    /// would.
    pub drop_after: Option<usize>,
}

impl Default for MemoryLinkConfig {
    fn default() -> Self {
        Self {
            chunk_size: None,
            chunk_delay: Duration::ZERO,
            drop_after: None,
        }
    }
}

struct Chunk {
    at: Instant,
    bytes: Vec<u8>,
}

/// One end of a pair of connected in-memory byte links.
pub struct MemoryLink {
    outbox: Option<mpsc::UnboundedSender<Chunk>>,
    inbox: Option<mpsc::UnboundedReceiver<Chunk>>,
    chunk_size: Option<usize>,
    chunk_delay: Duration,
    budget: Option<usize>,
    closed: bool,
}

impl MemoryLink {
    /// Two connected ends with no chunking, no delay and no fault.
    ///
    /// The first end is the client side and the second is the watch side.
    pub fn pair() -> (Self, Self) {
        Self::pair_with(MemoryLinkConfig::default())
    }

    /// Two connected ends shaped by `config`.
    ///
    /// `chunk_size` and `chunk_delay` apply to both directions; `drop_after` counts bytes written
    /// by the first (client) end.
    pub fn pair_with(config: MemoryLinkConfig) -> (Self, Self) {
        let (client_outbox, watch_inbox) = mpsc::unbounded_channel();
        let (watch_outbox, client_inbox) = mpsc::unbounded_channel();

        let client = Self {
            outbox: Some(client_outbox),
            inbox: Some(client_inbox),
            chunk_size: config.chunk_size,
            chunk_delay: config.chunk_delay,
            budget: config.drop_after,
            closed: false,
        };
        let watch = Self {
            outbox: Some(watch_outbox),
            inbox: Some(watch_inbox),
            chunk_size: config.chunk_size,
            chunk_delay: config.chunk_delay,
            budget: None,
            closed: false,
        };
        (client, watch)
    }

    /// Bytes still available to this end before [`MemoryLinkConfig::drop_after`] triggers.
    pub fn remaining_budget(&self) -> Option<usize> {
        self.budget
    }

    /// Drops the link in both directions and discards queued chunks.
    fn fault(&mut self) {
        self.closed = true;
        self.outbox = None;
        self.inbox = None;
    }

    fn forward(&self, bytes: &[u8]) -> Result<(), TransportError> {
        let Some(outbox) = self.outbox.as_ref() else {
            return Err(TransportError::Closed);
        };
        if bytes.is_empty() {
            return Ok(());
        }
        let chunk_size = self.chunk_size.unwrap_or(usize::MAX).max(1);
        let start = Instant::now();
        for (index, chunk) in bytes.chunks(chunk_size).enumerate() {
            let offset = u32::try_from(index).unwrap_or(u32::MAX);
            let at = start + self.chunk_delay.saturating_mul(offset);
            outbox
                .send(Chunk {
                    at,
                    bytes: chunk.to_vec(),
                })
                .map_err(|_| TransportError::Closed)?;
        }
        Ok(())
    }
}

impl Transport for MemoryLink {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        if self.closed {
            return Err(TransportError::Closed);
        }

        let mut allowed = bytes.len();
        let mut exhausted = false;
        if let Some(budget) = self.budget.as_mut() {
            if *budget < allowed {
                allowed = *budget;
                exhausted = true;
            }
            *budget -= allowed;
        }

        self.forward(&bytes[..allowed])?;
        if exhausted {
            self.fault();
            return Err(TransportError::Closed);
        }
        Ok(())
    }

    async fn read(&mut self) -> Option<Vec<u8>> {
        if self.closed {
            return None;
        }
        let chunk = {
            let inbox = self.inbox.as_mut()?;
            inbox.recv().await?
        };
        if self.closed {
            return None;
        }
        let now = Instant::now();
        if chunk.at > now {
            tokio::time::sleep_until(chunk.at).await;
        }
        if self.closed {
            return None;
        }
        Some(chunk.bytes)
    }

    async fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.outbox = None;
        self.inbox = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn bytes_flow_in_both_directions() {
        let (mut client, mut watch) = MemoryLink::pair();

        client.write(b"ping").await.expect("client write");
        assert_eq!(watch.read().await, Some(b"ping".to_vec()));

        watch.write(b"pong").await.expect("watch write");
        assert_eq!(client.read().await, Some(b"pong".to_vec()));
    }

    #[tokio::test(start_paused = true)]
    async fn chunks_arrive_in_order_with_the_configured_delay() {
        let (mut client, mut watch) = MemoryLink::pair_with(MemoryLinkConfig {
            chunk_size: Some(2),
            chunk_delay: Duration::from_millis(10),
            drop_after: None,
        });

        client.write(b"abcdef").await.expect("client write");

        let start = Instant::now();
        assert_eq!(watch.read().await, Some(b"ab".to_vec()));
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert_eq!(watch.read().await, Some(b"cd".to_vec()));
        assert!(start.elapsed() >= Duration::from_millis(10));
        assert_eq!(watch.read().await, Some(b"ef".to_vec()));
        assert!(start.elapsed() >= Duration::from_millis(20));

        client.close().await;
        assert_eq!(watch.read().await, None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_zero_chunk_size_is_treated_as_one_byte() {
        let (mut client, mut watch) = MemoryLink::pair_with(MemoryLinkConfig {
            chunk_size: Some(0),
            ..MemoryLinkConfig::default()
        });

        client.write(b"ab").await.expect("client write");
        assert_eq!(watch.read().await, Some(b"a".to_vec()));
        assert_eq!(watch.read().await, Some(b"b".to_vec()));
    }

    #[tokio::test(start_paused = true)]
    async fn closing_one_end_lets_the_peer_drain_then_reads_end() {
        let (mut client, mut watch) = MemoryLink::pair();
        client.write(b"last").await.expect("client write");
        client.close().await;

        assert_eq!(watch.read().await, Some(b"last".to_vec()));
        assert_eq!(watch.read().await, None);
        assert_eq!(watch.write(b"late").await, Err(TransportError::Closed));
    }

    #[tokio::test(start_paused = true)]
    async fn drop_after_delivers_the_budget_then_fails_the_write() {
        let (mut client, mut watch) = MemoryLink::pair_with(MemoryLinkConfig {
            drop_after: Some(3),
            ..MemoryLinkConfig::default()
        });

        assert_eq!(
            client.write(b"abcdef").await,
            Err(TransportError::Closed),
            "the write that crosses the budget fails"
        );
        assert_eq!(client.remaining_budget(), Some(0));
        assert_eq!(watch.read().await, Some(b"abc".to_vec()));
        assert_eq!(watch.read().await, None);
        assert_eq!(client.write(b"x").await, Err(TransportError::Closed));
    }

    #[tokio::test(start_paused = true)]
    async fn an_exhausted_budget_closes_before_any_more_bytes_are_delivered() {
        let (mut client, mut watch) = MemoryLink::pair_with(MemoryLinkConfig {
            drop_after: Some(4),
            ..MemoryLinkConfig::default()
        });

        client.write(b"1234").await.expect("exact budget succeeds");
        assert_eq!(client.remaining_budget(), Some(0));
        assert_eq!(client.write(b"5").await, Err(TransportError::Closed));
        assert_eq!(watch.read().await, Some(b"1234".to_vec()));
        assert_eq!(watch.read().await, None);
    }
}
