use crate::parser::{LogEvent, LunarLogParser};
use notify::{Config, RecommendedWatcher, RecursiveMode, Watcher};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatcherMessage {
    Status {
        found: bool,
        message: String,
        path: Option<PathBuf>,
    },
    Events(Vec<LogEvent>),
}

#[derive(Debug, Error)]
pub enum WatcherError {
    #[error(transparent)]
    Notify(#[from] notify::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub struct LogWatcher {
    log_path: PathBuf,
}

pub struct LogWatchHandle {
    stop_tx: Sender<()>,
    join: Option<JoinHandle<()>>,
}

impl LogWatcher {
    pub fn new(log_path: impl Into<PathBuf>) -> Self {
        Self {
            log_path: log_path.into(),
        }
    }

    pub fn default_lunar_log_path() -> PathBuf {
        home_dir().join(".lunarclient/profiles/1.8/logs/latest.log")
    }

    pub fn default_vanilla_latest_log_path() -> PathBuf {
        home_dir().join(".minecraft/logs/latest.log")
    }

    pub fn start_channel(self) -> Result<(LogWatchHandle, Receiver<WatcherMessage>), WatcherError> {
        let path = self.log_path;
        let parent = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let (msg_tx, msg_rx) = mpsc::channel();
        let (stop_tx, stop_rx) = mpsc::channel();
        let (notify_tx, notify_rx) = mpsc::channel();
        let mut watcher = RecommendedWatcher::new(notify_tx, Config::default())?;
        watcher.watch(&parent, RecursiveMode::NonRecursive)?;

        let join = thread::spawn(move || {
            let _watcher = watcher;
            let mut tailer = IncrementalTailer::new(path.clone());
            tailer.initialize_at_end();
            tailer.poll(&msg_tx);

            loop {
                if stop_rx.try_recv().is_ok() {
                    break;
                }
                match notify_rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(Ok(event)) => {
                        if event.paths.iter().any(|p| p == &path) {
                            tailer.poll(&msg_tx);
                        }
                    }
                    Ok(Err(err)) => {
                        let _ = msg_tx.send(WatcherMessage::Status {
                            found: false,
                            message: format!("Log watch error: {err}"),
                            path: Some(path.clone()),
                        });
                    }
                    Err(RecvTimeoutError::Timeout) => tailer.poll(&msg_tx),
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        Ok((
            LogWatchHandle {
                stop_tx,
                join: Some(join),
            },
            msg_rx,
        ))
    }
}

impl Drop for LogWatchHandle {
    fn drop(&mut self) {
        let _ = self.stop_tx.send(());
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

struct IncrementalTailer {
    path: PathBuf,
    parser: LunarLogParser,
    offset: u64,
    partial_line: String,
    last_status: Option<String>,
}

impl IncrementalTailer {
    fn new(path: PathBuf) -> Self {
        Self {
            path,
            parser: LunarLogParser::new(),
            offset: 0,
            partial_line: String::new(),
            last_status: None,
        }
    }

    fn initialize_at_end(&mut self) {
        self.offset = file_size(&self.path).unwrap_or(0);
    }

    fn poll(&mut self, tx: &Sender<WatcherMessage>) {
        if !self.path.exists() {
            self.report(tx, false, "Log not found".to_string(), None);
            self.offset = 0;
            self.partial_line.clear();
            self.parser.reset();
            return;
        }

        let size = file_size(&self.path).unwrap_or(0);
        if size < self.offset {
            self.offset = 0;
            self.partial_line.clear();
            self.parser.reset();
        }
        self.report_status(tx);
        if size <= self.offset {
            return;
        }

        match self.read_new_bytes() {
            Ok(text) if !text.is_empty() => self.consume_text(&text, tx),
            Ok(_) => {}
            Err(err) => self.report(
                tx,
                false,
                format!("Could not read log: {err}"),
                Some(self.path.clone()),
            ),
        }
    }

    fn read_new_bytes(&mut self) -> Result<String, std::io::Error> {
        let mut file = File::open(&self.path)?;
        file.seek(SeekFrom::Start(self.offset))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        self.offset += bytes.len() as u64;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    fn consume_text(&mut self, text: &str, tx: &Sender<WatcherMessage>) {
        let combined = format!("{}{}", self.partial_line, text);
        let complete = combined.ends_with('\n') || combined.ends_with('\r');
        let mut lines: Vec<&str> = combined.lines().collect();
        self.partial_line = if complete {
            String::new()
        } else {
            lines.pop().unwrap_or("").to_string()
        };
        let mut events = Vec::new();
        for line in lines {
            events.extend(self.parser.consume(line));
        }
        if !events.is_empty() {
            let _ = tx.send(WatcherMessage::Events(events));
        }
    }

    fn report_status(&mut self, tx: &Sender<WatcherMessage>) {
        self.report(
            tx,
            true,
            "Watching Minecraft latest.log".into(),
            Some(self.path.clone()),
        );
    }

    fn report(
        &mut self,
        tx: &Sender<WatcherMessage>,
        found: bool,
        message: String,
        path: Option<PathBuf>,
    ) {
        if self.last_status.as_deref() == Some(&message) {
            return;
        }
        self.last_status = Some(message.clone());
        let _ = tx.send(WatcherMessage::Status {
            found,
            message,
            path,
        });
    }
}

fn file_size(path: &Path) -> Result<u64, std::io::Error> {
    Ok(fs::metadata(path)?.len())
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::RosterIdentity;
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[test]
    fn watcher_reads_only_new_appended_events() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let folder = PathBuf::from("target/test-logs").join(format!("watcher-{unique}"));
        fs::create_dir_all(&folder).unwrap();
        let log = folder.join("latest.log");
        fs::write(&log, "old line that must not be replayed\n").unwrap();

        let watcher = LogWatcher::new(&log);
        let (_handle, rx) = watcher.start_channel().unwrap();
        let _ = rx.recv_timeout(Duration::from_secs(2)).unwrap();

        let mut file = OpenOptions::new().append(true).open(&log).unwrap();
        writeln!(
            file,
            "[18:00:00] [Client thread/INFO]: [CHAT] NewPlayer has joined (1/1)!"
        )
        .unwrap();

        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut received = false;
        while std::time::Instant::now() < deadline {
            if let Ok(WatcherMessage::Events(events)) = rx.recv_timeout(Duration::from_millis(200))
            {
                if events.contains(&LogEvent::Roster(vec![RosterIdentity::new(
                    "NewPlayer",
                    false,
                )])) {
                    received = true;
                    break;
                }
            }
        }
        assert!(received);
        let _ = fs::remove_dir_all(folder);
    }
}
