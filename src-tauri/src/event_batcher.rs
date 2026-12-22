//! Coalescing between the `pi` stdout reader and the UI.
//!
//! One reader owns one batcher: deltas queue up and leave as a single
//! `pi://events` batch every [`BATCH_INTERVAL_MS`], while anything the UI must
//! see at once (a tool call, the end of a turn) drains the buffer immediately.
//!
//! Two rules keep the buffer bounded while a stalled UI stops draining it:
//! a delta that continues the previous event of the same kind is merged into
//! that event instead of being queued on its own, and at [`MAX_BUFFER`] only
//! progress noise — `tool_execution_update` — is discarded. Every other event
//! reaches the frontend.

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
        // A delta that continues the newest event is the same content split by
        // the process's chunking: merge it into that event. A stalled UI then
        // grows one string per stream instead of one vector entry per chunk,
        // and the batch reaches the frontend with the text already joined.
        if let Some(last) = self.pending.last_mut() {
            match (last, &event) {
                (PiEvent::TextDelta { delta: pending }, PiEvent::TextDelta { delta }) => {
                    pending.push_str(delta);
                    return BatchAction::Queue;
                }
                (PiEvent::ThinkingDelta { delta: pending }, PiEvent::ThinkingDelta { delta }) => {
                    pending.push_str(delta);
                    return BatchAction::Queue;
                }
                _ => {}
            }
        }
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
        | PiEvent::TurnStatus { .. }
        | PiEvent::SegmentClosed { .. }
        | PiEvent::StepsUpdated { .. }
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

    fn text(delta: &str) -> PiEvent {
        PiEvent::TextDelta {
            delta: delta.into(),
        }
    }

    fn thinking(delta: &str) -> PiEvent {
        PiEvent::ThinkingDelta {
            delta: delta.into(),
        }
    }

    fn delta_of(event: &PiEvent) -> &str {
        match event {
            PiEvent::TextDelta { delta } | PiEvent::ThinkingDelta { delta } => delta,
            other => panic!("not a delta: {other:?}"),
        }
    }

    #[test]
    fn terminal_events_flush_immediately_and_updates_are_droppable() {
        let mut b = EventBatcher::new();
        assert_eq!(b.push(text("x")), BatchAction::Queue);
        assert_eq!(
            b.push(PiEvent::Done {
                message_id: "m".into(),
                stopped: false
            }),
            BatchAction::FlushNow
        );
        let _ = b.take();

        // Updates do not coalesce, so they are what fills the buffer.
        for _ in 0..MAX_BUFFER {
            assert_eq!(b.push(update()), BatchAction::Queue);
        }
        assert_eq!(b.push(update()), BatchAction::DropIntermediate);
    }

    #[test]
    fn every_other_event_survives_a_full_buffer_in_order() {
        let mut b = EventBatcher::new();
        for _ in 0..MAX_BUFFER {
            let _ = b.push(update());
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
        assert_eq!(drained.len(), MAX_BUFFER + 2);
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

    #[test]
    fn consecutive_text_deltas_coalesce() {
        let mut b = EventBatcher::new();
        assert_eq!(b.push(text("Hel")), BatchAction::Queue);
        assert_eq!(b.push(text("lo")), BatchAction::Queue);
        assert_eq!(b.push(text(", wor")), BatchAction::Queue);
        assert_eq!(b.push(text("ld")), BatchAction::Queue);

        let drained = b.take();
        assert_eq!(drained.len(), 1, "one entry per stream, not per chunk");
        assert_eq!(delta_of(&drained[0]), "Hello, world");

        // Thinking text coalesces the same way, on its own entry.
        assert_eq!(b.push(thinking("W")), BatchAction::Queue);
        assert_eq!(b.push(thinking("hy")), BatchAction::Queue);
        let drained = b.take();
        assert_eq!(drained.len(), 1);
        assert_eq!(delta_of(&drained[0]), "Why");
    }

    #[test]
    fn coalescing_stops_at_a_non_delta_event() {
        let mut b = EventBatcher::new();
        assert_eq!(b.push(text("a")), BatchAction::Queue);
        assert_eq!(b.push(thinking("t")), BatchAction::Queue);
        assert_eq!(b.push(text("b")), BatchAction::Queue);
        assert_eq!(b.push(update()), BatchAction::Queue);
        assert_eq!(b.push(text("c")), BatchAction::Queue);

        let drained = b.take();
        assert_eq!(drained.len(), 5, "a non-delta event ends every merge run");
        assert_eq!(delta_of(&drained[0]), "a");
        assert_eq!(delta_of(&drained[1]), "t");
        assert_eq!(delta_of(&drained[2]), "b");
        assert!(matches!(&drained[3], PiEvent::ToolExecutionUpdate { .. }));
        assert_eq!(delta_of(&drained[4]), "c");
    }

    #[test]
    fn coalescing_keeps_a_stalled_buffer_bounded() {
        let mut b = EventBatcher::new();
        for _ in 0..MAX_BUFFER * 3 {
            b.push(text("token "));
        }
        let drained = b.take();
        assert_eq!(drained.len(), 1);
        assert_eq!(
            delta_of(&drained[0]).matches("token ").count(),
            MAX_BUFFER * 3
        );
    }
}
