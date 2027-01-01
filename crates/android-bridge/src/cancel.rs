//! Cooperative cancellation tokens for serialized Android JNI preview renders.
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) const PREVIEW_CANCELLED: i64 = -1;
pub(super) const PREVIEW_WIDE_GAMUT: u32 = 0x4000;
pub(super) const PREVIEW_NEEDS_RESIZE: u32 = 0x8000;

pub(super) struct CancelRegistry {
    generation: AtomicU64,
}

impl CancelRegistry {
    pub(super) const fn new() -> Self {
        Self {
            generation: AtomicU64::new(1),
        }
    }

    /// Advance the active generation so any older in-flight render observes cancellation.
    pub(super) fn bump(&self) -> u64 {
        self.generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1)
    }

    /// Cancels only this still-current request, without invalidating any newer
    /// render which has already superseded it.
    pub(super) fn cancel_if_current(&self, token: u64) -> bool {
        token != 0
            && self
                .generation
                .compare_exchange(
                    token,
                    token.wrapping_add(1),
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok()
    }

    /// Observe the foreground generation without superseding it.
    pub(super) fn snapshot(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Returns true if `token` is non-zero and older than the latest cancelled generation.
    pub(super) fn is_cancelled(&self, token: u64) -> bool {
        token != 0 && self.generation.load(Ordering::Acquire) > token
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_cancellation_cannot_advance_a_newer_request() {
        let reg = CancelRegistry::new();
        let old = reg.bump();
        let current = reg.bump();
        assert!(!reg.cancel_if_current(0));
        assert!(!reg.cancel_if_current(old));
        assert!(!reg.is_cancelled(current));
        assert!(reg.cancel_if_current(current));
        assert!(reg.is_cancelled(current));
        let next = reg.bump();
        assert!(!reg.cancel_if_current(current));
        assert!(!reg.is_cancelled(next));
    }

    #[test]
    fn newer_generation_cancels_prior_tokens_but_zero_token_never_cancels() {
        let reg = CancelRegistry::new();
        let t1 = reg.bump();
        assert!(!reg.is_cancelled(0));
        assert!(!reg.is_cancelled(t1));
        assert_eq!(reg.snapshot(), t1);
        let t2 = reg.bump();
        assert_eq!(reg.snapshot(), t2);
        assert!(t2 > t1);
        assert!(reg.is_cancelled(t1));
        assert!(!reg.is_cancelled(t2));
        assert!(!reg.is_cancelled(0));
        assert_eq!(PREVIEW_CANCELLED, -1);
        assert_eq!(PREVIEW_WIDE_GAMUT & PREVIEW_NEEDS_RESIZE, 0);
        assert_eq!((PREVIEW_WIDE_GAMUT | PREVIEW_NEEDS_RESIZE) & 0x3fff, 0);
    }
}
