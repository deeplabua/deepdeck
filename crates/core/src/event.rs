//! Events — one JSON line each in `events.jsonl`. The log is the source of truth;
//! the board is a fold over it (see [`crate::fold`]).
//!
//! Compatibility rule: the meaning of a field never changes within a `v`. New
//! optional fields are fine; anything else bumps [`EVENT_VERSION`] and the reader
//! keeps understanding the old shape.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Current event schema version, written into every event as `v`.
pub const EVENT_VERSION: u32 = 1;

/// Who produced the event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// A Claude Code hook.
    Claude,
    /// The person at the keyboard (TUI or CLI).
    User,
    /// An agent calling `ddeck plan|step|ask|idea…` from its shell.
    Agent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub v: u32,
    pub ts: Timestamp,
    pub src: Source,
    /// Claude Code `session_id`; absent for manual notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(flatten)]
    pub body: EventBody,
}

impl Event {
    pub fn new(ts: Timestamp, src: Source, session: Option<String>, body: EventBody) -> Self {
        Self {
            v: EVENT_VERSION,
            ts,
            src,
            session,
            body,
        }
    }

    /// The `kind` string as written in the log.
    pub fn kind(&self) -> &'static str {
        self.body.kind()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data")]
pub enum EventBody {
    /// `SessionStart`. `source` is `startup | resume | clear | compact`.
    #[serde(rename = "agent.started")]
    AgentStarted {
        source: String,
        /// `HERDR_PANE_ID` of the agent's pane, when it runs inside herdr
        /// (added after v1 shipped; optional, so old lines still parse).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        herdr_pane: Option<String>,
    },

    /// `UserPromptSubmit`, text already truncated.
    #[serde(rename = "user.prompt")]
    UserPrompt { text: String },

    /// `UserPromptSubmit` with a message from another agent, not from the user.
    /// Up to 0.7.2 these were logged as `user.prompt`; [`parse_line`] converts them.
    #[serde(rename = "agent.message")]
    AgentMessage {
        /// The sender's session name.
        from: String,
        text: String,
    },

    /// `TaskCreate` / `TaskUpdate`: a point change to one task of the agent's plan.
    /// Fields that the tool call did not touch are `None`.
    #[serde(rename = "task.upsert")]
    TaskUpsert {
        task_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subject: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        status: Option<TaskStatus>,
    },

    /// `TodoWrite`: the whole plan at once (older Claude Code versions).
    #[serde(rename = "plan.snapshot")]
    PlanSnapshot { tasks: Vec<PlanItem> },

    /// The user confirmed that the prompt sent at `at` (same session) was meant
    /// for another session: hide it and the turn that answered it.
    #[serde(rename = "prompt.retract")]
    PromptRetract {
        at: Timestamp,
        /// Project it was meant for, if the user said.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<String>,
    },

    /// The agent's own summary of its session so far: what was done, decided,
    /// left open. The latest one is what the next session reads first.
    #[serde(rename = "session.summary")]
    SessionSummary { text: String },

    /// The project's roadmap — what comes after the current request (later
    /// sessions, steps for the user). Project-level: survives sessions.
    #[serde(rename = "roadmap.set")]
    RoadmapSet { steps: Vec<PlanItem> },

    /// Progress on roadmap step `n` (1-based).
    #[serde(rename = "roadmap.step")]
    RoadmapStep { n: usize, status: TaskStatus },

    /// `Notification`: the agent is blocked on the user.
    #[serde(rename = "agent.waiting")]
    AgentWaiting {
        text: String,
        /// Claude Code `notification_type`, e.g. `permission_prompt`, `idle_prompt`,
        /// or [`REASON_QUESTION`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },

    /// The user answered the agent's question: it is working again.
    #[serde(rename = "agent.resumed")]
    AgentResumed {},

    /// `Stop`: the agent finished its turn.
    #[serde(rename = "agent.stopped")]
    AgentStopped {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recap: Option<String>,
    },

    /// `SessionEnd`.
    #[serde(rename = "agent.ended")]
    AgentEnded {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },

    #[serde(rename = "note.add")]
    NoteAdd {
        id: String,
        #[serde(rename = "type")]
        note_type: NoteType,
        text: String,
        /// A command for the user to run themselves (`handoff` notes; added
        /// after v1 shipped, optional). DeepDeck shows and copies it, never runs it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run: Option<String>,
    },

    #[serde(rename = "note.update")]
    NoteUpdate { id: String, text: String },

    #[serde(rename = "note.done")]
    NoteDone { id: String },

    /// Undo of `note.done`: the note is open again.
    #[serde(rename = "note.reopen")]
    NoteReopen { id: String },

    #[serde(rename = "note.delete")]
    NoteDelete { id: String },

    /// A saved project command (runbook entry): set or replace by `name`.
    /// References to secrets only (`dv run --item …`), never their values.
    #[serde(rename = "cmd.set")]
    CmdSet { name: String, command: String },

    #[serde(rename = "cmd.delete")]
    CmdDelete { name: String },
}

impl EventBody {
    pub fn kind(&self) -> &'static str {
        match self {
            EventBody::AgentStarted { .. } => "agent.started",
            EventBody::UserPrompt { .. } => "user.prompt",
            EventBody::AgentMessage { .. } => "agent.message",
            EventBody::TaskUpsert { .. } => "task.upsert",
            EventBody::PlanSnapshot { .. } => "plan.snapshot",
            EventBody::PromptRetract { .. } => "prompt.retract",
            EventBody::SessionSummary { .. } => "session.summary",
            EventBody::RoadmapSet { .. } => "roadmap.set",
            EventBody::RoadmapStep { .. } => "roadmap.step",
            EventBody::AgentWaiting { .. } => "agent.waiting",
            EventBody::AgentResumed {} => "agent.resumed",
            EventBody::AgentStopped { .. } => "agent.stopped",
            EventBody::AgentEnded { .. } => "agent.ended",
            EventBody::NoteAdd { .. } => "note.add",
            EventBody::NoteUpdate { .. } => "note.update",
            EventBody::NoteDone { .. } => "note.done",
            EventBody::NoteDelete { .. } => "note.delete",
            EventBody::NoteReopen { .. } => "note.reopen",
            EventBody::CmdSet { .. } => "cmd.set",
            EventBody::CmdDelete { .. } => "cmd.delete",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    InProgress,
    Completed,
    /// `TaskUpdate` with `status: "deleted"` removes the task.
    Deleted,
    /// Anything a future Claude Code version invents.
    #[serde(other)]
    Unknown,
}

impl TaskStatus {
    /// Lenient parse of a status string from a hook payload.
    pub fn parse(s: &str) -> Self {
        match s {
            "pending" => TaskStatus::Pending,
            "in_progress" => TaskStatus::InProgress,
            "completed" => TaskStatus::Completed,
            "deleted" => TaskStatus::Deleted,
            _ => TaskStatus::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanItem {
    pub subject: String,
    pub status: TaskStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteType {
    Task,
    Question,
    Idea,
    /// Something only the user can do or check: on a device, with an account,
    /// a command the agent may not run. Older readers skip these lines.
    Handoff,
}

/// `agent.waiting` reason for a question the agent asked with `AskUserQuestion`;
/// the text is the question.
pub const REASON_QUESTION: &str = "question";
/// Claude Code sends this notification for permission requests and, a few
/// seconds late and with the same text, for questions.
pub const REASON_PERMISSION: &str = "permission_prompt";
/// `AgentWaiting::reason` when the turn is over and nothing is blocked.
pub const REASON_IDLE: &str = "idle_prompt";

/// Session id used for agent CLI calls made outside a Claude Code session
/// (no `CLAUDE_CODE_SESSION_ID`), e.g. by hand from a shell.
pub const CLI_SESSION: &str = "cli";

/// `n_` + nanoseconds since the epoch in base 36: unique per keystroke and
/// sortable within the same era.
pub fn note_id(now: Timestamp) -> String {
    let mut n = now.as_nanosecond().unsigned_abs();
    let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    while n > 0 {
        out.push(digits[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    format!("n_{}", String::from_utf8(out).expect("ascii"))
}

/// Parse one log line. Unknown kinds and broken lines yield `None` so that an
/// older reader never fails on a newer log.
pub fn parse_line(line: &str) -> Option<Event> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let mut event: Event = serde_json::from_str(line).ok()?;
    if let EventBody::UserPrompt { text } = &event.body
        && let Some((from, text)) = crate::hooks::peer_message(text)
    {
        event.body = EventBody::AgentMessage { from, text };
    }
    Some(event)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts() -> Timestamp {
        "2026-10-31T06:22:04Z".parse().unwrap()
    }

    #[test]
    fn old_peer_messages_are_converted() {
        let line = |text: &str| {
            serde_json::json!({
                "v": 1, "ts": "2026-12-19T09:28:15Z", "src": "claude", "session": "s",
                "kind": "user.prompt", "data": {"text": text},
            })
            .to_string()
        };
        let body = |text: &str| parse_line(&line(text)).unwrap().body;
        assert_eq!(
            body(
                "<cross-session-message from=\"uds:/tmp/cc-socks/4.sock\" from-name=\"recipe-box-06\" from-mode=\"prompting\"> Dark mode is comm…"
            ),
            EventBody::AgentMessage {
                from: "recipe-box-06".into(),
                text: "Dark mode is comm…".into(),
            }
        );
        // Cut inside the tag: no text survived, but no tag is shown either.
        assert_eq!(
            body("<cross-session-message from=\"uds:/tmp/4.sock\" from-name=\"a very long na…"),
            EventBody::AgentMessage {
                from: "a very long na…".into(),
                text: "…".into(),
            }
        );
        assert_eq!(body("go"), EventBody::UserPrompt { text: "go".into() });
    }

    #[test]
    fn serializes_as_documented() {
        let e = Event::new(
            ts(),
            Source::Claude,
            Some("8f3".into()),
            EventBody::AgentWaiting {
                text: "Claude needs your permission".into(),
                reason: Some("permission_prompt".into()),
            },
        );
        let s = serde_json::to_string(&e).unwrap();
        assert_eq!(
            s,
            r#"{"v":1,"ts":"2026-10-31T06:22:04Z","src":"claude","session":"8f3","kind":"agent.waiting","data":{"text":"Claude needs your permission","reason":"permission_prompt"}}"#
        );
        assert_eq!(parse_line(&s), Some(e));
    }

    #[test]
    fn note_round_trip() {
        let e = Event::new(
            ts(),
            Source::User,
            None,
            EventBody::NoteAdd {
                id: "n_1".into(),
                note_type: NoteType::Idea,
                text: "export to Bitwarden JSON".into(),
                run: None,
            },
        );
        let s = serde_json::to_string(&e).unwrap();
        assert!(s.contains(r#""kind":"note.add","data":{"id":"n_1","type":"idea""#));
        assert_eq!(parse_line(&s), Some(e));
    }

    #[test]
    fn handoff_with_command_round_trip() {
        let e = Event::new(
            ts(),
            Source::Agent,
            Some("s".into()),
            EventBody::NoteAdd {
                id: "n_2".into(),
                note_type: NoteType::Handoff,
                text: "Allow board commands".into(),
                run: Some("sh allow.sh".into()),
            },
        );
        let s = serde_json::to_string(&e).unwrap();
        assert!(
            s.contains(r#""type":"handoff","text":"Allow board commands","run":"sh allow.sh""#)
        );
        assert_eq!(parse_line(&s), Some(e));
        // Lines written before `run` existed still parse.
        let old = r#"{"v":1,"ts":"2026-10-31T06:22:04Z","src":"user","kind":"note.add","data":{"id":"n_1","type":"idea","text":"x"}}"#;
        assert!(matches!(
            parse_line(old).unwrap().body,
            EventBody::NoteAdd { run: None, .. }
        ));
    }

    #[test]
    fn unknown_kind_and_garbage_are_skipped() {
        assert_eq!(
            parse_line(
                r#"{"v":2,"ts":"2026-10-31T06:22:04Z","src":"claude","kind":"agent.teleported","data":{}}"#
            ),
            None
        );
        assert_eq!(parse_line("{not json"), None);
        assert_eq!(parse_line("   "), None);
    }

    #[test]
    fn unknown_task_status_is_tolerated() {
        let line = r#"{"v":1,"ts":"2026-10-31T06:22:04Z","src":"claude","session":"s","kind":"task.upsert","data":{"task_id":"1","status":"blocked"}}"#;
        let e = parse_line(line).unwrap();
        assert_eq!(
            e.body,
            EventBody::TaskUpsert {
                task_id: "1".into(),
                subject: None,
                status: Some(TaskStatus::Unknown)
            }
        );
    }
}
