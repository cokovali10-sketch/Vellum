//! Linear-style task, cycle, and Kanban board projection engine.

use std::collections::{BTreeMap, BTreeSet};
use vellum_core::{now_ms, Priority, TaskStatus, VellumId};

/// A single trackable task / issue in Vellum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: VellumId,
    pub key: String,
    pub title: String,
    pub status: TaskStatus,
    pub priority: Priority,
    pub cycle: Option<String>,
    pub tags: BTreeSet<String>,
    pub linked_page: Option<String>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

/// In-memory task board with deterministic human keys (`VEL-1`, `VEL-2`, ...).
#[derive(Debug, Clone, Default)]
pub struct TaskBoard {
    pub prefix: String,
    pub next_num: u64,
    pub tasks: BTreeMap<String, Task>,
}

impl TaskBoard {
    pub fn new(prefix: impl Into<String>) -> Self {
        Self {
            prefix: prefix.into(),
            next_num: 1,
            tasks: BTreeMap::new(),
        }
    }

    /// Create and insert a new task with an auto-incremented human key.
    pub fn create(&mut self, title: impl Into<String>, priority: Priority) -> Task {
        let key = format!("{}-{}", self.prefix, self.next_num);
        self.next_num += 1;
        let ts = now_ms();
        let task = Task {
            id: VellumId::from_seed("tsk", &key),
            key: key.clone(),
            title: title.into(),
            status: TaskStatus::Todo,
            priority,
            cycle: None,
            tags: BTreeSet::new(),
            linked_page: None,
            created_at_ms: ts,
            updated_at_ms: ts,
        };
        self.tasks.insert(key, task.clone());
        task
    }

    /// Move a task to a new workflow status.
    pub fn set_status(&mut self, key: &str, status: TaskStatus) -> bool {
        if let Some(t) = self.tasks.get_mut(key) {
            t.status = status;
            t.updated_at_ms = now_ms();
            true
        } else {
            false
        }
    }

    /// Group tasks by workflow status (Kanban board projection).
    pub fn kanban_columns(&self) -> BTreeMap<TaskStatus, Vec<&Task>> {
        let mut cols: BTreeMap<TaskStatus, Vec<&Task>> = BTreeMap::new();
        for t in self.tasks.values() {
            cols.entry(t.status).or_default().push(t);
        }
        for col in cols.values_mut() {
            col.sort_by(|a, b| b.priority.cmp(&a.priority).then_with(|| a.key.cmp(&b.key)));
        }
        cols
    }

    /// Compute completion percentage across non-cancelled tasks.
    pub fn completion_pct(&self) -> f64 {
        let active: Vec<&Task> = self
            .tasks
            .values()
            .filter(|t| t.status != TaskStatus::Cancelled)
            .collect();
        if active.is_empty() {
            return 0.0;
        }
        let done = active
            .iter()
            .filter(|t| t.status == TaskStatus::Done)
            .count();
        (done as f64 / active.len() as f64) * 100.0
    }

    /// Persist board atomically as TSV (`key\tstatus\tpriority\ttitle`).
    pub fn save_tsv(&self, path: &std::path::Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| format!("create tasks dir: {}", e))?;
            }
        }
        let mut out = format!("prefix={}\nnext={}\n", self.prefix, self.next_num);
        for t in self.tasks.values() {
            let safe_title = t.title.replace(['\t', '\n', '\r'], " ");
            out.push_str(&format!(
                "t\t{}\t{}\t{}\t{}\n",
                t.key,
                t.status.as_str(),
                t.priority.as_str(),
                safe_title
            ));
        }
        let tmp = path.with_extension("tmp");
        {
            use std::io::Write;
            let mut f =
                std::fs::File::create(&tmp).map_err(|e| format!("write temp tasks: {}", e))?;
            f.write_all(out.as_bytes())
                .map_err(|e| format!("write temp tasks: {}", e))?;
            f.sync_all()
                .map_err(|e| format!("sync temp tasks: {}", e))?;
        }
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        std::fs::rename(&tmp, path).map_err(|e| format!("commit tasks: {}", e))
    }

    /// Load a previously saved board from TSV (returns empty board if file does not exist).
    pub fn load_tsv(path: &std::path::Path, default_prefix: &str) -> Self {
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::new(default_prefix);
        };
        let mut board = Self::new(default_prefix);
        for line in raw.lines() {
            if let Some(v) = line.strip_prefix("prefix=") {
                board.prefix = v.to_string();
            } else if let Some(v) = line.strip_prefix("next=") {
                if let Ok(n) = v.parse::<u64>() {
                    board.next_num = n.max(1);
                }
            } else if let Some(rest) = line.strip_prefix("t\t") {
                let mut parts = rest.splitn(4, '\t');
                let (Some(key), Some(st), Some(pr), Some(title)) =
                    (parts.next(), parts.next(), parts.next(), parts.next())
                else {
                    continue;
                };
                let ts = now_ms();
                board.tasks.insert(
                    key.to_string(),
                    Task {
                        id: VellumId::from_seed("tsk", key),
                        key: key.to_string(),
                        title: title.to_string(),
                        status: TaskStatus::parse(st).unwrap_or(TaskStatus::Todo),
                        priority: Priority::parse(pr).unwrap_or(Priority::Medium),
                        cycle: None,
                        tags: BTreeSet::new(),
                        linked_page: None,
                        created_at_ms: ts,
                        updated_at_ms: ts,
                    },
                );
            }
        }
        board
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_moves_and_projects_kanban_columns() {
        let mut board = TaskBoard::new("VEL");
        let t1 = board.create("Implement CRDT", Priority::Urgent);
        let t2 = board.create("Design UI", Priority::High);
        assert_eq!(t1.key, "VEL-1");
        assert_eq!(t2.key, "VEL-2");
        assert!(board.set_status("VEL-1", TaskStatus::Done));
        assert!((board.completion_pct() - 50.0).abs() < 1e-6);
        let cols = board.kanban_columns();
        assert_eq!(cols.get(&TaskStatus::Done).map(Vec::len), Some(1));
        assert_eq!(cols.get(&TaskStatus::Todo).map(Vec::len), Some(1));
    }
}
