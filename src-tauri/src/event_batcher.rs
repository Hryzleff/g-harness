//! Coalescing between the `pi` stdout reader and the UI.
//!
//! One reader owns one batcher: deltas queue up and leave as a single
//! `pi://events` batch every [`BATCH_INTERVAL_MS`], while anything the UI must
//! see at once (a tool call, the end of a turn) drains the buffer immediately.
//! The buffer is capped, but only progress noise — `tool_execution_update` — is
//! ever discarded: every other event reaches the frontend.

use crate::models::PiEvent;

pub const BATCH_INTERVAL_MS: u64 = 32;
pub const MAX_BUFFER: usize = 1000;

/// What the caller must do with the event it just pushed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchAction {
    /// Buffered; it leaves with the next tick.
    Queue,
    /// The buffer must leave now, in this turn: the UI cannot wait for a tick.
    FlushNow,
    /// The buffer is full and this event is only progress noise: discarded.
    DropIntermediate,
}

#[derive(Default)]
pub struct EventBatcher {
    pending: Vec<PiEvent>,
}

impl EventBatcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, event: PiEvent) -> BatchAction {
        // At the cap only the intermediate variant is dropped: a delta the
        // model is still streaming is replaceable, a `done` is not.
        if self.pending.len() >= MAX_BUFFER && matches!(event, PiEvent::ToolExecutionUpdate { .. })
        {
            return BatchAction::DropIntermediate;
        }
        let action = action_for(&event);
        self.pending.push(event);
        action
    }

    pub fn take(&mut self) -> Vec<PiEvent> {
        std::mem::take(&mut self.pending)
    }
}

fn action_for(event: &PiEvent) -> BatchAction {
    match event {
        PiEvent::TextDelta { .. } | PiEvent::ThinkingDelta { .. } => BatchAction::Queue,
        PiEvent::ToolExecutionUpdate { .. } => BatchAction::Queue,
        PiEvent::ToolCallStart { .. }
        | PiEvent::ToolCallResult { .. }
        | PiEvent::ToolApprovalRequest { .. }
        | PiEvent::Error { .. }
        | PiEvent::UsageUpdated { .. }
        | PiEvent::ContextRestarted { .. }
        | PiEvent::Done { .. } => BatchAction::FlushNow,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update() -> PiEvent {
        PiEvent::ToolExecutionUpdate {
            tool_call_id: "call_1".into(),
            output: "partial".into(),
        }
    }

    #[test]
    fn terminal_events_flush_immediately_and_updates_are_droppable() {
        let mut b = EventBatcher::new();
        assert_eq!(
            b.push(PiEvent::TextDelta { delta: "x".into() }),
            BatchAction::Queue
        );
        assert_eq!(
            b.push(PiEvent::Done {
                message_id: "m".into(),
                stopped: false
            }),
            BatchAction::FlushNow
        );
        for _ in 0..MAX_BUFFER {
            let _ = b.push(PiEvent::TextDelta { delta: "y".into() });
        }
        assert_eq!(b.push(update()), BatchAction::DropIntermediate);
    }

    #[test]
    fn every_other_event_survives_a_full_buffer_in_order() {
        let mut b = EventBatcher::new();
        for _ in 0..MAX_BUFFER + 7 {
            let _ = b.push(PiEvent::ThinkingDelta { delta: "t".into() });
        }
        assert_eq!(
            b.push(PiEvent::Error {
                message: "boom".into()
            }),
            BatchAction::FlushNow
        );
        assert_eq!(
            b.push(PiEvent::Done {
                message_id: "m".into(),
                stopped: true
            }),
            BatchAction::FlushNow
        );
        let drained = b.take();
        assert_eq!(drained.len(), MAX_BUFFER + 9);
        assert!(matches!(&drained[drained.len() - 2], PiEvent::Error { .. }));
        assert!(matches!(&drained[drained.len() - 1], PiEvent::Done { .. }));
        assert!(b.take().is_empty());
    }

    #[test]
    fn an_update_below_the_cap_is_kept_and_queued() {
        let mut b = EventBatcher::new();
        assert_eq!(b.push(update()), BatchAction::Queue);
        assert_eq!(b.take().len(), 1);
    }
}
