//! Operating-system random bytes behind a testable trait.
//!
//! Port of `HuaweiSecureRandom.bytes(count:)`
//! (`macos/Sources/HuaweiWatchCore/HuaweiAuthentication.swift`); spec:
//! `HuaweiCrypto.generateNonce` and `HuaweiCrypto.initializationVector`
//! (`devices/huawei/HuaweiCrypto.java`).
//!
//! Every crypto function that needs randomness takes a [`SecureRandom`] argument. The Swift
//! reference does the same through the `random:` seam on `HuaweiTransactionCrypto.nextIV` and
//! `HuaweiEnvelopeCipher.init`; the default is always the operating-system source. Tests inject a
//! deterministic source instead of drawing real bytes.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Mutex;

use thiserror::Error;

/// A random source could not provide bytes.
///
/// Port of the `unsupported("secure random number generation failed")` branch of
/// `HuaweiSecureRandom.bytes(count:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiAuthentication.swift`).
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum RandomError {
    /// The platform random generator reported a failure.
    #[error("secure random number generation failed")]
    Failed,
    /// A scripted test source ran out of chunks.
    #[error("scripted secure random source is exhausted")]
    Exhausted,
    /// A scripted test source was asked for a different length than it was given.
    #[error(
        "scripted secure random source expected {expected} bytes but was asked for {requested}"
    )]
    UnexpectedLength {
        /// Length of the next scripted chunk.
        expected: usize,
        /// Length the caller requested.
        requested: usize,
    },
}

/// A source of cryptographically strong random bytes.
///
/// The shape mirrors the Swift `(Int) throws -> Data` closure: the caller asks for a count and the
/// source returns that many bytes. Returning a different length is possible (and is what the
/// fixture suite exercises), so callers that require an exact length must check it.
pub trait SecureRandom: Send + Sync {
    /// Returns `count` random bytes.
    fn bytes(&self, count: usize) -> Result<Vec<u8>, RandomError>;

    /// Fills `dest`, requiring the source to return exactly `dest.len()` bytes.
    ///
    /// Convenience for callers that already know the length; a short or long answer is an error.
    fn fill(&self, dest: &mut [u8]) -> Result<(), RandomError> {
        let bytes = self.bytes(dest.len())?;
        if bytes.len() != dest.len() {
            return Err(RandomError::UnexpectedLength {
                expected: bytes.len(),
                requested: dest.len(),
            });
        }
        dest.copy_from_slice(&bytes);
        Ok(())
    }
}

/// Operating-system randomness.
///
/// Port of `HuaweiSecureRandom.bytes(count:)` (SecRandomCopyBytes) and of Java's
/// `SecureRandom.nextBytes` in `HuaweiCrypto.generateNonce`.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsRandom;

impl SecureRandom for OsRandom {
    fn bytes(&self, count: usize) -> Result<Vec<u8>, RandomError> {
        let mut buffer = vec![0_u8; count];
        getrandom::fill(&mut buffer).map_err(|_| RandomError::Failed)?;
        Ok(buffer)
    }
}

/// Deterministic SHA-256 counter source for tests and transcript replay.
///
/// Not a cryptographic random generator: it exists so a test can pin every IV and nonce without
/// changing the calling code, mirroring the fixed-randomness seams of the fixtures.
pub struct SeededRandom {
    seed: Vec<u8>,
    counter: Mutex<u64>,
}

impl SeededRandom {
    /// Creates a source that expands `seed` with SHA-256 blocks.
    #[must_use]
    pub fn new(seed: impl Into<Vec<u8>>) -> Self {
        Self {
            seed: seed.into(),
            counter: Mutex::new(0),
        }
    }

    /// Creates a source from an integer seed.
    #[must_use]
    pub fn from_u64(seed: u64) -> Self {
        Self::new(seed.to_be_bytes().to_vec())
    }
}

impl fmt::Debug for SeededRandom {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SeededRandom")
            .field("seed", &"<redacted>")
            .finish_non_exhaustive()
    }
}

impl SecureRandom for SeededRandom {
    fn bytes(&self, count: usize) -> Result<Vec<u8>, RandomError> {
        let mut counter = self.counter.lock().map_err(|_| RandomError::Failed)?;
        let mut output = Vec::with_capacity(count);
        while output.len() < count {
            let mut block = self.seed.clone();
            block.extend_from_slice(&counter.to_be_bytes());
            output.extend_from_slice(&crate::crypto::primitives::sha256(&block));
            *counter = counter.wrapping_add(1);
        }
        output.truncate(count);
        Ok(output)
    }
}

/// A test source that hands out pre-scripted chunks in order.
///
/// Each request must match the length of the next chunk, so a test can assert the exact count a
/// function asks for (the Swift tests do this inside their injected closures).
pub struct ScriptedRandom {
    chunks: Mutex<VecDeque<Vec<u8>>>,
}

impl ScriptedRandom {
    /// Creates a source from the chunks it will return, in order.
    #[must_use]
    pub fn new<I>(chunks: I) -> Self
    where
        I: IntoIterator<Item = Vec<u8>>,
    {
        Self {
            chunks: Mutex::new(chunks.into_iter().collect()),
        }
    }

    /// Number of chunks that have not been handed out yet.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.chunks
            .lock()
            .map(|chunks| chunks.len())
            .unwrap_or_default()
    }
}

impl fmt::Debug for ScriptedRandom {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ScriptedRandom")
            .field("remaining", &self.remaining())
            .finish()
    }
}

impl SecureRandom for ScriptedRandom {
    fn bytes(&self, count: usize) -> Result<Vec<u8>, RandomError> {
        let mut chunks = self.chunks.lock().map_err(|_| RandomError::Failed)?;
        let expected = chunks.front().ok_or(RandomError::Exhausted)?.len();
        if expected != count {
            return Err(RandomError::UnexpectedLength {
                expected,
                requested: count,
            });
        }
        chunks.pop_front().ok_or(RandomError::Exhausted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_random_returns_the_requested_length() {
        let source = OsRandom;
        assert_eq!(source.bytes(0).expect("zero bytes").len(), 0);
        assert_eq!(source.bytes(12).expect("12 bytes").len(), 12);
        assert_eq!(source.bytes(32).expect("32 bytes").len(), 32);
    }

    #[test]
    fn os_random_fill_requires_an_exact_length() {
        let source = OsRandom;
        let mut buffer = [0_u8; 16];
        source.fill(&mut buffer).expect("fill");
        assert!(buffer.iter().any(|byte| *byte != 0));
    }

    #[test]
    fn seeded_random_is_deterministic_and_streams_blocks() {
        let first = SeededRandom::new(b"fixture".to_vec());
        let second = SeededRandom::new(b"fixture".to_vec());
        let a = first.bytes(40).expect("bytes");
        let b = second.bytes(40).expect("bytes");
        assert_eq!(a, b);
        assert_eq!(a.len(), 40);
        let c = first.bytes(40).expect("bytes");
        assert_ne!(a, c, "successive draws must advance the stream");
        let other = SeededRandom::from_u64(7).bytes(16).expect("bytes");
        assert_ne!(a[..16], other[..]);
    }

    #[test]
    fn scripted_random_checks_lengths_and_exhaustion() {
        let source = ScriptedRandom::new([vec![0xaa; 12], vec![0xbb; 16]]);
        assert_eq!(source.bytes(12).expect("first chunk"), vec![0xaa; 12]);
        assert_eq!(source.remaining(), 1);
        assert_eq!(
            source.bytes(15),
            Err(RandomError::UnexpectedLength {
                expected: 16,
                requested: 15
            })
        );
        assert_eq!(source.bytes(16).expect("second chunk"), vec![0xbb; 16]);
        assert_eq!(source.bytes(1), Err(RandomError::Exhausted));
    }
}
