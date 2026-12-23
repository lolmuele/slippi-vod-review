//! Reading and writing the students file on a thread of its own, so the UI never waits on the disk.

use crossbeam_channel::{Receiver, Sender, unbounded};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use svr_core::session::write_atomic;
use svr_core::students::{Students, StudentsError};

/// What the thread has to say.
#[derive(Debug, PartialEq)]
pub enum Reply {
    /// The file, once at start; with what was wrong with it, if anything.
    Loaded(Students, Option<String>),
    SaveFailed(String),
}

pub struct Store {
    tx: Option<Sender<Students>>,
    rx: Receiver<Reply>,
    thread: Option<JoinHandle<()>>,
}

impl Store {
    /// `None`: nothing is read or kept.
    pub fn start(path: Option<PathBuf>, wake: impl Fn() + Send + 'static) -> Self {
        let (tx, saves) = unbounded();
        let (replies, rx) = unbounded();
        let thread = std::thread::Builder::new()
            .name("students".into())
            .spawn(move || run(path, saves, replies, wake))
            .ok();
        Self {
            tx: Some(tx),
            rx,
            thread,
        }
    }

    pub fn poll(&self) -> Option<Reply> {
        self.rx.try_recv().ok()
    }

    pub fn save(&self, s: Students) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(s);
        }
    }

    /// Write what was sent, then stop (the app is closing).
    pub fn shutdown(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// The file's students. `Err`: it must stay as it is, so nothing can be saved.
fn load(path: &Path) -> Result<(Students, Option<String>), String> {
    let at = path.display();
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok((Students::default(), None)),
        Err(e) => {
            return Err(format!(
                "Couldn't read {at}: {e}. Changes to students won't be saved."
            ));
        }
    };
    match Students::from_json(&bytes) {
        Ok(s) => Ok((s, None)),
        Err(StudentsError::TooNew(_)) => Err(format!(
            "{at} was written by a newer version of the app. It is left alone, so changes to students won't be saved."
        )),
        Err(StudentsError::Invalid(e)) => {
            // Notes can't be made again: the file is put aside, never over one put aside before.
            let aside = (1..1000)
                .map(|n| path.with_extension(format!("json.damaged-{n}")))
                .find(|p| !p.exists());
            match aside.map(|p| std::fs::rename(path, &p).map(|()| p)) {
                Some(Ok(p)) => Ok((
                    Students::default(),
                    Some(format!(
                        "The students file is damaged ({e}). It was kept as {}.",
                        p.display()
                    )),
                )),
                _ => Err(format!(
                    "{at} is damaged ({e}) and couldn't be put aside. Changes to students won't be saved."
                )),
            }
        }
    }
}

fn run(path: Option<PathBuf>, saves: Receiver<Students>, replies: Sender<Reply>, wake: impl Fn()) {
    let send = |r: Reply| {
        let _ = replies.send(r);
        wake();
    };
    let (students, warning, writable) = match path.as_deref().map(load) {
        None => (Students::default(), None, false),
        Some(Ok((s, w))) => (s, w, true),
        Some(Err(why)) => (Students::default(), Some(why), false),
    };
    send(Reply::Loaded(students, warning));
    while let Ok(mut s) = saves.recv() {
        // Only the newest matters.
        while let Ok(newer) = saves.try_recv() {
            s = newer;
        }
        let Some(path) = path.as_deref().filter(|_| writable) else {
            continue;
        };
        let written = serde_json::to_vec_pretty(&s)
            .map_err(std::io::Error::other)
            .and_then(|json| write_atomic(path, &json));
        if let Err(e) = written {
            send(Reply::SaveFailed(format!("Couldn't save the students: {e}")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use svr_core::students::Student;

    fn loaded(s: &Store) -> (Students, Option<String>) {
        match s.rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Reply::Loaded(s, w)) => (s, w),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn students_are_there_again_after_a_restart() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("data/students.json");
        let mut store = Store::start(Some(path.clone()), || {});
        assert_eq!(loaded(&store), (Students::default(), None));
        let mut s = Students::default();
        for name in ["a", "b"] {
            s.students.push(Student::new(name));
            store.save(s.clone());
        }
        store.shutdown();
        assert_eq!(loaded(&Store::start(Some(path), || {})), (s, None));
    }

    #[test]
    fn a_file_we_cant_read_is_never_lost() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("students.json");
        let save_one = || {
            let mut store = Store::start(Some(path.clone()), || {});
            let (s, warning) = loaded(&store);
            assert!(s.students.is_empty() && warning.is_some());
            let mut s = Students::default();
            s.students.push(Student::new("new"));
            store.save(s);
            store.shutdown();
        };
        // A newer version's stays as it is.
        let newer = br#"{"schema_version":99}"#;
        std::fs::write(&path, newer).unwrap();
        save_one();
        assert_eq!(std::fs::read(&path).unwrap(), newer);
        // Damaged ones are put aside, each of them.
        for (n, text) in [(1, "{one"), (2, "{two")] {
            std::fs::write(&path, text).unwrap();
            save_one();
            let aside = path.with_extension(format!("json.damaged-{n}"));
            assert_eq!(std::fs::read_to_string(aside).unwrap(), text);
            assert!(std::fs::read_to_string(&path).unwrap().contains("new"));
        }
    }
}
