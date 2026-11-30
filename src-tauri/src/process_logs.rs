//! Asynchronous stdout/stderr capture for a spawned `winws.exe` process.
//!
//! The module deliberately does not own `ZapretState`: `zapret.rs` remains the
//! owner of `Child`, while this module owns only the pipe reader threads and a
//! bounded diagnostic history.  stdout and stderr are read by separate threads
//! so a busy stream cannot fill the other stream's OS pipe and suspend the
//! child process.

use std::{
    collections::VecDeque,
    io::{self, Read},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
};

use tauri::{AppHandle, Emitter};

/// Maximum size of one event sent to the frontend.
const READ_BUFFER_SIZE: usize = 8 * 1024;
/// Maximum retained output across both streams, in bytes.
const MAX_HISTORY_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug)]
enum Stream {
    Stdout,
    Stderr,
}

impl Stream {
    fn level(self) -> &'static str {
        match self {
            Self::Stdout => "info",
            Self::Stderr => "error",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Stdout => "stdout",
            Self::Stderr => "stderr",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CapturedLog {
    pub stream: &'static str,
    pub message: String,
}

#[derive(Default)]
struct History {
    entries: VecDeque<CapturedLog>,
    bytes: usize,
    dropped_bytes: usize,
}

/// A cheap handle to the bounded output history.
///
/// Reader threads keep running after this value is dropped. This is intentional:
/// dropping a frontend-side handle must not close the pipe and block `winws`.
#[derive(Clone)]
pub struct ProcessLogCapture {
    pid: u32,
    history: Arc<Mutex<History>>,
    readers: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl ProcessLogCapture {
    /// PID associated with this capture.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Returns the output retained so far, oldest entry first.
    pub fn snapshot(&self) -> Vec<CapturedLog> {
        self.history
            .lock()
            .map(|history| history.entries.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Returns the number of bytes evicted because the bounded history was full.
    pub fn dropped_bytes(&self) -> usize {
        self.history
            .lock()
            .map(|history| history.dropped_bytes)
            .unwrap_or_default()
    }

    /// Joins reader threads. Call this only after the child has exited or its
    /// pipes have been closed; otherwise joining can wait for the child forever.
    pub fn join(self) {
        if let Ok(mut readers) = self.readers.lock() {
            for reader in readers.drain(..) {
                let _ = reader.join();
            }
        }
    }
}

/// Configure a command before `spawn`.
///
/// This must replace `stdout(Stdio::null())` and `stderr(Stdio::null())` in the
/// caller. Keeping stdin null and CREATE_NO_WINDOW in the caller is fine.
pub fn pipe_output(command: &mut Command) {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
}

/// Takes both pipes from an already spawned child and starts independent reader
/// threads. The child remains owned by the caller (`ZapretState.child`).
///
/// The function fails instead of silently capturing only one stream, because a
/// missing reader on either stream can eventually block the child on Windows.
pub fn attach(app: &AppHandle, child: &mut Child) -> Result<ProcessLogCapture, String> {
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "winws stdout не подключён к pipe".to_string())?;
    let stderr = match child.stderr.take() {
        Some(stderr) => stderr,
        None => return Err("winws stderr не подключён к pipe".to_string()),
    };

    let pid = child.id();
    let history = Arc::new(Mutex::new(History::default()));
    let readers = Arc::new(Mutex::new(Vec::with_capacity(2)));

    spawn_reader(
        app.clone(),
        Stream::Stdout,
        stdout,
        Arc::clone(&history),
        Arc::clone(&readers),
    )?;
    if let Err(error) = spawn_reader(
        app.clone(),
        Stream::Stderr,
        stderr,
        history.clone(),
        readers.clone(),
    ) {
        // The caller must kill and wait for the child when attachment fails.
        return Err(error);
    }

    Ok(ProcessLogCapture {
        pid,
        history,
        readers,
    })
}

fn spawn_reader<R: Read + Send + 'static>(
    app: AppHandle,
    stream: Stream,
    mut reader: R,
    history: Arc<Mutex<History>>,
    readers: Arc<Mutex<Vec<JoinHandle<()>>>>,
) -> Result<(), String> {
    let handle = thread::Builder::new()
        .name(format!("winws-{}-reader", stream.name()))
        .spawn(move || {
            let mut buffer = [0_u8; READ_BUFFER_SIZE];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(size) => record_chunk(&app, stream, &buffer[..size], &history),
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => {
                        record_message(
                            &app,
                            stream,
                            format!("Не удалось прочитать {} winws: {error}", stream.name()),
                            &history,
                        );
                        break;
                    }
                }
            }
        })
        .map_err(|error| {
            format!(
                "Не удалось запустить reader {} winws: {error}",
                stream.name()
            )
        })?;

    readers
        .lock()
        .map_err(|_| "Ошибка состояния reader winws".to_string())?
        .push(handle);
    Ok(())
}

fn record_chunk(app: &AppHandle, stream: Stream, bytes: &[u8], history: &Arc<Mutex<History>>) {
    // winws.exe is a Windows console program and writes diagnostics in CP1251.
    // Decode explicitly instead of treating the bytes as UTF-8 (which produces
    // mojibake for Cyrillic messages). CR is removed only at the end so normal
    // Windows lines remain neat.
    let message = encoding_rs::WINDOWS_1251
        .decode(bytes)
        .0
        .trim_end_matches(['\r', '\n'])
        .to_string();
    if !message.is_empty() {
        record_message(app, stream, message, history);
    }
}

fn record_message(app: &AppHandle, stream: Stream, message: String, history: &Arc<Mutex<History>>) {
    let bytes = message.len();
    if let Ok(mut history) = history.lock() {
        history.entries.push_back(CapturedLog {
            stream: stream.name(),
            message: message.clone(),
        });
        history.bytes += bytes;
        while history.bytes > MAX_HISTORY_BYTES {
            if let Some(old) = history.entries.pop_front() {
                history.bytes = history.bytes.saturating_sub(old.message.len());
                history.dropped_bytes = history.dropped_bytes.saturating_add(old.message.len());
            } else {
                history.bytes = 0;
                break;
            }
        }
    }

    // The event is intentionally the same event shape used by zapret.rs, with
    // an additional source field for consumers that want to distinguish pipes.
    let _ = app.emit(
        "terminal-log",
        serde_json::json!({
            "message": message,
            "level": stream.level(),
            "source": stream.name(),
        }),
    );
}

/// Report the exit status obtained by the code that owns/reaps the Child.
/// All paths that call `wait` or observe `try_wait` must call this exactly once.
pub fn report_exit(app: &AppHandle, pid: u32, status: &std::process::ExitStatus) {
    let level = if status.success() { "info" } else { "error" };
    let _ = app.emit(
        "terminal-log",
        serde_json::json!({
            "message": format!("winws.exe завершился, PID {pid}: {status}"),
            "level": level,
            "source": "process",
            "pid": pid,
        }),
    );
}
