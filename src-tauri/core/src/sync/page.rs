//! Asking the app window for something and waiting for its answer. Port of askPage in desktop/sync/ipc.js.
//! The page owns the planner data and does the merging; this side only carries sealed messages.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

pub trait Page: Send + Sync {
    /// Sends `msg` to the page and returns its answer, or a short plain-words error.
    fn ask(&self, msg: Value, timeout: Duration) -> Result<Value, String>;
}

/// Sends `{id, msg}` to the page. Returns false when there is no window to send to.
pub type Send2Page = Box<dyn Fn(Value) -> bool + Send + Sync>;

pub struct PageBridge {
    pending: Mutex<HashMap<u64, mpsc::Sender<Option<Value>>>>,
    next: AtomicU64,
    send: Send2Page,
}

impl PageBridge {
    pub fn new(send: Send2Page) -> Self {
        PageBridge { pending: Mutex::new(HashMap::new()), next: AtomicU64::new(1), send }
    }

    fn take(&self, id: u64) -> Option<mpsc::Sender<Option<Value>>> {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id)
    }

    /// The page's answer to a request: `Some(value)` when it merged, `None` when it could not.
    pub fn reply(&self, id: u64, value: Option<Value>) {
        if let Some(tx) = self.take(id) {
            let _ = tx.send(value);
        }
    }

    /// Ends every wait (the program is closing).
    pub fn shutdown(&self) {
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
}

impl Page for PageBridge {
    fn ask(&self, msg: Value, timeout: Duration) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::channel();
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
        if !(self.send)(json!({ "id": id, "msg": msg })) {
            self.take(id);
            return Err("The app window is not available.".into());
        }
        match rx.recv_timeout(timeout) {
            Ok(Some(v)) => Ok(v),
            Ok(None) => Err("The app could not merge the data.".into()),
            Err(_) => {
                self.take(id);
                Err("The app window did not answer.".into())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn the_answer_comes_back_to_the_right_question() {
        let b: Arc<PageBridge> = Arc::new_cyclic(|weak: &std::sync::Weak<PageBridge>| {
            let w = weak.clone();
            PageBridge::new(Box::new(move |v| {
                // the "page": answers on another thread with the id it was given
                let id = v["id"].as_u64().unwrap();
                let echo = v["msg"].clone();
                let b = w.upgrade();
                std::thread::spawn(move || {
                    if let Some(b) = b {
                        b.reply(id, Some(json!({ "echo": echo })));
                    }
                });
                true
            }))
        });
        assert_eq!(b.ask(json!({"op": "sync"}), Duration::from_secs(5)).unwrap(), json!({"echo": {"op": "sync"}}));
        assert_eq!(b.ask(json!(2), Duration::from_secs(5)).unwrap(), json!({"echo": 2}));
    }

    #[test]
    fn no_window_no_answer_and_failed_merge_have_plain_messages() {
        let none = PageBridge::new(Box::new(|_| false));
        assert_eq!(none.ask(json!(1), Duration::from_secs(1)).unwrap_err(), "The app window is not available.");
        let silent = PageBridge::new(Box::new(|_| true));
        assert_eq!(silent.ask(json!(1), Duration::from_millis(50)).unwrap_err(), "The app window did not answer.");
        assert!(silent.pending.lock().unwrap().is_empty(), "a timed-out question is forgotten");
        let failing: Arc<PageBridge> = Arc::new_cyclic(|weak: &std::sync::Weak<PageBridge>| {
            let w = weak.clone();
            PageBridge::new(Box::new(move |v| {
                let (id, b) = (v["id"].as_u64().unwrap(), w.upgrade());
                std::thread::spawn(move || {
                    if let Some(b) = b {
                        b.reply(id, None);
                    }
                });
                true
            }))
        });
        assert_eq!(failing.ask(json!(1), Duration::from_secs(5)).unwrap_err(), "The app could not merge the data.");
    }

    #[test]
    fn a_late_or_unknown_reply_is_ignored_and_shutdown_ends_waits() {
        let b = Arc::new(PageBridge::new(Box::new(|_| true)));
        b.reply(999, Some(json!(1)));
        let b2 = b.clone();
        let waiter = std::thread::spawn(move || b2.ask(json!(1), Duration::from_secs(30)));
        std::thread::sleep(Duration::from_millis(100));
        b.shutdown();
        assert_eq!(waiter.join().unwrap().unwrap_err(), "The app window did not answer.");
    }
}
