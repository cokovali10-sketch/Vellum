//! Core domain primitives for the Vellum local-first Knowledge & Task OS.

pub mod json;

use std::collections::BTreeSet;
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

/// Current UTC timestamp in Unix milliseconds.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Deterministic FNV-1a 64-bit hex digest used for stable IDs and checksums.
pub fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:016x}", h)
}

/// Strongly typed unique identifier for pages, blocks, tasks, and workspaces.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VellumId(pub String);

impl VellumId {
    /// Generate a readable prefixed ID from a seed string.
    pub fn from_seed(prefix: &str, seed: &str) -> Self {
        let digest = fnv1a_hex(seed.as_bytes());
        Self(format!("{}_{}", prefix, &digest[..12]))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for VellumId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Unified domain error type for Vellum crates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VellumError {
    NotFound(String),
    InvalidInput(String),
    Io(String),
    Conflict(String),
    Corrupted(String),
}

impl fmt::Display for VellumError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VellumError::NotFound(m) => write!(f, "not found: {}", m),
            VellumError::InvalidInput(m) => write!(f, "invalid input: {}", m),
            VellumError::Io(m) => write!(f, "io error: {}", m),
            VellumError::Conflict(m) => write!(f, "conflict: {}", m),
            VellumError::Corrupted(m) => write!(f, "corrupted data: {}", m),
        }
    }
}

impl std::error::Error for VellumError {}

pub type VellumResult<T> = Result<T, VellumError>;

/// Rich content block types inside a Vellum page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    Heading(u8),
    BulletItem,
    Todo { checked: bool },
    Quote,
    Code { language: String },
    Callout { tone: String },
    Divider,
}

/// A single addressable block belonging to a [`Page`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub id: VellumId,
    pub kind: BlockKind,
    pub text: String,
    pub updated_at_ms: u64,
}

/// A local-first knowledge page (backed by Markdown on disk).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub id: VellumId,
    pub slug: String,
    pub title: String,
    pub tags: BTreeSet<String>,
    pub blocks: Vec<Block>,
    pub links: BTreeSet<String>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

impl Page {
    /// Convert an arbitrary title into a safe lowercase ASCII/Unicode slug.
    pub fn slugify(title: &str) -> String {
        let mut out = String::new();
        let mut prev_dash = false;
        for ch in title.trim().chars() {
            if ch.is_alphanumeric() {
                for lc in ch.to_lowercase() {
                    out.push(lc);
                }
                prev_dash = false;
            } else if !prev_dash && !out.is_empty() {
                out.push('-');
                prev_dash = true;
            }
        }
        let trimmed = out.trim_end_matches('-').to_string();
        if trimmed.is_empty() {
            "untitled".to_string()
        } else {
            trimmed
        }
    }
}

/// Linear-style task workflow status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TaskStatus {
    Backlog,
    Todo,
    InProgress,
    InReview,
    Done,
    Cancelled,
}

impl TaskStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            TaskStatus::Backlog => "backlog",
            TaskStatus::Todo => "todo",
            TaskStatus::InProgress => "in_progress",
            TaskStatus::InReview => "in_review",
            TaskStatus::Done => "done",
            TaskStatus::Cancelled => "cancelled",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "backlog" => Some(TaskStatus::Backlog),
            "todo" => Some(TaskStatus::Todo),
            "in_progress" | "in-progress" | "doing" => Some(TaskStatus::InProgress),
            "in_review" | "in-review" | "review" => Some(TaskStatus::InReview),
            "done" | "closed" => Some(TaskStatus::Done),
            "cancelled" | "canceled" => Some(TaskStatus::Cancelled),
            _ => None,
        }
    }
}

/// Task priority rank.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    None,
    Low,
    Medium,
    High,
    Urgent,
}

impl Priority {
    pub fn as_str(self) -> &'static str {
        match self {
            Priority::None => "none",
            Priority::Low => "low",
            Priority::Medium => "medium",
            Priority::High => "high",
            Priority::Urgent => "urgent",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "none" | "p4" => Some(Priority::None),
            "low" | "p3" => Some(Priority::Low),
            "medium" | "med" | "p2" => Some(Priority::Medium),
            "high" | "p1" => Some(Priority::High),
            "urgent" | "critical" | "p0" => Some(Priority::Urgent),
            _ => None,
        }
    }
}

/// Escape text safely for compact JSON serialization without external crates.
pub fn json_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugifies_and_generates_deterministic_ids() {
        assert_eq!(Page::slugify("Hello, World! v2"), "hello-world-v2");
        assert_eq!(Page::slugify("   "), "untitled");
        let a = VellumId::from_seed("pg", "roadmap");
        let b = VellumId::from_seed("pg", "roadmap");
        assert_eq!(a, b);
        assert!(a.as_str().starts_with("pg_"));
    }

    #[test]
    fn parses_task_status_and_priority_aliases() {
        assert_eq!(TaskStatus::parse("doing"), Some(TaskStatus::InProgress));
        assert_eq!(TaskStatus::parse("done"), Some(TaskStatus::Done));
        assert_eq!(Priority::parse("p0"), Some(Priority::Urgent));
        assert_eq!(Priority::parse("med"), Some(Priority::Medium));
    }
}
