use crate::models::{Task, TaskStatus};
use crate::settings::history_path;
use std::fs;

const MAX_TERMINAL_TASKS: usize = 60;

pub struct TaskStore {
    /// 最新的任务排在最前面
    pub tasks: Vec<Task>,
    next_id: u64,
}

impl TaskStore {
    pub fn load() -> Self {
        let mut store = Self {
            tasks: Vec::new(),
            next_id: 1,
        };
        if let Ok(text) = fs::read_to_string(history_path()) {
            if let Ok(tasks) = serde_json::from_str::<Vec<Task>>(&text) {
                store.tasks = tasks
                    .into_iter()
                    .map(|mut t| {
                        if matches!(
                            t.status,
                            TaskStatus::Queued | TaskStatus::Running | TaskStatus::Merging
                        ) {
                            t.status = TaskStatus::Canceled;
                            if t.finished_at.is_none() {
                                t.finished_at = Some(t.created_at);
                            }
                        }
                        t.cancel_flag = None;
                        t.pid = None;
                        t
                    })
                    .collect();
            }
        }
        store.next_id = store.tasks.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        store
    }

    pub fn alloc_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn add_front(&mut self, task: Task) {
        self.tasks.insert(0, task);
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }

    pub fn remove(&mut self, id: u64) {
        self.tasks.retain(|t| t.id != id);
    }

    pub fn active_count(&self) -> usize {
        self.tasks.iter().filter(|t| !t.is_terminal()).count()
    }

    pub fn running_count(&self) -> usize {
        self.tasks
            .iter()
            .filter(|t| matches!(t.status, TaskStatus::Running | TaskStatus::Merging))
            .count()
    }

    pub fn terminal_count(&self) -> usize {
        self.tasks.iter().filter(|t| t.is_terminal()).count()
    }

    pub fn save_history(&self) {
        let terminal: Vec<Task> = self
            .tasks
            .iter()
            .filter(|t| t.is_terminal())
            .cloned()
            .collect();
        if let Ok(text) = serde_json::to_string_pretty(&terminal) {
            let _ = fs::write(history_path(), text);
        }
    }

    /// 只保留最近 MAX_TERMINAL_TASKS 条终态记录（列表末尾是最旧的）
    pub fn prune(&mut self) {
        let terminal_count = self.terminal_count();
        if terminal_count <= MAX_TERMINAL_TASKS {
            return;
        }
        let mut to_remove = terminal_count - MAX_TERMINAL_TASKS;
        let mut remove_ids = Vec::new();
        for t in self.tasks.iter().rev() {
            if to_remove == 0 {
                break;
            }
            if t.is_terminal() {
                remove_ids.push(t.id);
                to_remove -= 1;
            }
        }
        self.tasks.retain(|t| !remove_ids.contains(&t.id));
    }

    pub fn clear_terminal(&mut self) {
        self.tasks.retain(|t| !t.is_terminal());
        self.save_history();
    }
}
