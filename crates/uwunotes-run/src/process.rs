//! Starting the shell, streaming what it prints, and stopping it.
//!
//! Stopping means everything it started: `npm run dev` is a shell, a node and
//! whatever node spawned, and killing only the shell leaves the rest running
//! with nobody to see it. On Unix the shell gets a process group of its own
//! and the whole group is killed; on Windows it goes into a job object, which
//! Windows also closes — killing everything in it — when the editor exits or
//! crashes.

use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use crate::output::{Chunk, Stream, Tail, Utf8Carry, OUTPUT_LIMIT};
use crate::quote::Shell;

/// How long output collects before it is sent on. Short enough to look live,
/// long enough that `yes` does not turn into a million messages.
const BATCH: Duration = Duration::from_millis(40);

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    /// `None` when the process was ended by a signal, which includes
    /// being cancelled on Unix.
    pub code: Option<i32>,
    pub millis: u64,
    pub cancelled: bool,
}

/// Stops a running command and everything it started. Safe to call from any
/// thread, more than once, and after the command has ended.
#[derive(Debug)]
pub struct Killer {
    killed: AtomicBool,
    #[cfg(unix)]
    group: i32,
    #[cfg(windows)]
    job: std::os::windows::io::OwnedHandle,
}

impl Killer {
    pub fn kill(&self) {
        self.killed.store(true, Ordering::SeqCst);
        #[cfg(unix)]
        // SAFETY: killpg takes plain integers. The group is the one the shell
        // was started in (`process_group(0)` makes its pid the group id).
        unsafe {
            libc::killpg(self.group, libc::SIGKILL);
        }
        #[cfg(windows)]
        // SAFETY: the job handle is owned by `self` and still open.
        unsafe {
            use std::os::windows::io::AsRawHandle;
            windows_sys::Win32::System::JobObjects::TerminateJobObject(self.job.as_raw_handle(), 1);
        }
    }

    pub fn was_killed(&self) -> bool {
        self.killed.load(Ordering::SeqCst)
    }
}

/// Runs `line` in `shell` inside `cwd` until it and its output are done.
///
/// `started` receives the [`Killer`] as soon as the process exists, so it can
/// be cancelled from elsewhere. `on_output` gets the text in batches, plus
/// whether older output had to be dropped to stay under [`OUTPUT_LIMIT`].
/// Blocks the calling thread.
pub fn run(
    shell: Shell,
    line: &str,
    cwd: &Path,
    started: impl FnOnce(Arc<Killer>),
    mut on_output: impl FnMut(Vec<Chunk>, bool),
) -> io::Result<Finished> {
    let begin = Instant::now();
    let (mut child, killer) = spawn(shell.effective(), line, cwd)?;
    started(Arc::clone(&killer));

    let (sender, receiver) = mpsc::channel::<(Stream, Vec<u8>)>();
    if let Some(pipe) = child.stdout.take() {
        pump(pipe, Stream::Stdout, sender.clone());
    }
    if let Some(pipe) = child.stderr.take() {
        pump(pipe, Stream::Stderr, sender.clone());
    }
    drop(sender);

    // The pipes close when the last process holding them ends, which can be
    // later than the shell: a background job keeps them open until it is done
    // or cancelled.
    let mut carry = [Utf8Carry::default(), Utf8Carry::default()];
    let mut tail = Tail::new(OUTPUT_LIMIT);
    while let Ok((stream, bytes)) = receiver.recv() {
        tail.push(stream, &carry[stream as usize].push(&bytes));
        let deadline = Instant::now() + BATCH;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match receiver.recv_timeout(left) {
                Ok((stream, bytes)) => tail.push(stream, &carry[stream as usize].push(&bytes)),
                Err(_) => break,
            }
        }
        let (chunks, dropped) = tail.take();
        on_output(chunks, dropped);
    }
    tail.push(Stream::Stdout, &carry[0].finish());
    tail.push(Stream::Stderr, &carry[1].finish());
    if !tail.is_empty() {
        let (chunks, dropped) = tail.take();
        on_output(chunks, dropped);
    }

    let status = child.wait()?;
    Ok(Finished {
        code: status.code(),
        millis: u64::try_from(begin.elapsed().as_millis()).unwrap_or(u64::MAX),
        cancelled: killer.was_killed(),
    })
}

fn pump(
    mut pipe: impl Read + Send + 'static,
    stream: Stream,
    sender: mpsc::Sender<(Stream, Vec<u8>)>,
) {
    thread::spawn(move || {
        let mut buffer = vec![0; 64 * 1024];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    if sender.send((stream, buffer[..read].to_vec())).is_err() {
                        break;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });
}

#[cfg(unix)]
fn spawn(_shell: Shell, line: &str, cwd: &Path) -> io::Result<(Child, Arc<Killer>)> {
    use std::os::unix::process::CommandExt;

    let child = Command::new("/bin/sh")
        .arg("-c")
        .arg(line)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()?;
    let group = i32::try_from(child.id()).map_err(io::Error::other)?;
    Ok((
        child,
        Arc::new(Killer {
            killed: AtomicBool::new(false),
            group,
        }),
    ))
}

#[cfg(windows)]
fn spawn(shell: Shell, line: &str, cwd: &Path) -> io::Result<(Child, Arc<Killer>)> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

    // By full path, so a cmd.exe lying in the working folder is never the one
    // that runs.
    let system = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:\\Windows".into())
        .join("System32");
    let mut command = match shell {
        Shell::PowerShell => {
            let mut command = Command::new(system.join("WindowsPowerShell\\v1.0\\powershell.exe"));
            // Encoded, so no layer of Windows argument parsing gets a say in
            // the script. UTF-8 out, so umlauts survive the pipe.
            let script = format!(
                "[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false\n{line}"
            );
            command.args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-EncodedCommand",
            ]);
            command.arg(encode_powershell(&script));
            command
        }
        _ => {
            let mut command = Command::new(system.join("cmd.exe"));
            // /S /C "…": cmd strips exactly the outer quotes and runs the rest.
            // /D skips AutoRun from the registry, /V:OFF keeps `!` literal, and
            // code page 65001 makes most tools print UTF-8.
            command.raw_arg(format!("/D /V:OFF /S /C \"chcp 65001>nul & {line}\""));
            command
        }
    };

    // SAFETY: plain Win32 calls on a handle this function owns; a failure is
    // checked and turned into an io::Error before the handle is used.
    let job = unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = u32::try_from(std::mem::size_of_val(&info)).map_err(io::Error::other)?;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            std::ptr::addr_of!(info).cast(),
            size,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        job
    };

    let mut child = command
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    // SAFETY: both handles are open: the job above, the child just spawned.
    if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0 {
        let error = io::Error::last_os_error();
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok((
        child,
        Arc::new(Killer {
            killed: AtomicBool::new(false),
            job,
        }),
    ))
}

/// Base64 of the script as UTF-16LE, which is what `-EncodedCommand` takes.
#[cfg_attr(not(windows), allow(dead_code))]
fn encode_powershell(script: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let n = group
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= group.len() {
                out.push(char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quote::{expand, Placeholders};

    fn collect(shell: Shell, line: &str) -> (String, String, Finished) {
        let (mut out, mut err) = (String::new(), String::new());
        let finished = run(
            shell,
            line,
            &std::env::temp_dir(),
            |_| {},
            |chunks, _| {
                for chunk in chunks {
                    match chunk.stream {
                        Stream::Stdout => out.push_str(&chunk.text),
                        Stream::Stderr => err.push_str(&chunk.text),
                    }
                }
            },
        )
        .unwrap();
        (out, err, finished)
    }

    #[test]
    fn base64_matches_the_known_vectors() {
        // "a" in UTF-16LE is 61 00.
        assert_eq!(encode_powershell("a"), "YQA=");
        assert_eq!(encode_powershell("ab"), "YQBiAA==");
        assert_eq!(encode_powershell("abc"), "YQBiAGMA");
    }

    /// The real test of the quoting: the shell hands the nasty value on as
    /// one literal argument, with nothing run and nothing expanded.
    #[cfg(unix)]
    #[test]
    fn a_quoted_value_reaches_the_program_unchanged() {
        let nasty = "a b; echo HACK | $(echo x) `y` ' \" \\ $HOME \n end";
        let values = Placeholders {
            file: None,
            selection: nasty,
        };
        let line = expand("printf %s {auswahl}", Shell::Sh, &values).unwrap();
        let (out, _, finished) = collect(Shell::Sh, &line);
        assert_eq!(finished.code, Some(0));
        assert_eq!(out, nasty);
    }

    #[cfg(windows)]
    #[test]
    fn cmd_echoes_the_value_without_running_or_expanding_it() {
        let values = Placeholders {
            file: None,
            selection: r#"a b & echo HACK | "q" %PATH% ^ !"#,
        };
        let line = expand("echo {auswahl}", Shell::Cmd, &values).unwrap();
        let (out, _, finished) = collect(Shell::Cmd, &line);
        assert_eq!(finished.code, Some(0));
        // cmd's echo prints its argument as written, quotes and all.
        assert_eq!(out.trim_end(), r#""a b & echo HACK | ""q"" %PATH% ^ !""#);
    }

    #[cfg(windows)]
    #[test]
    fn powershell_gets_the_value_unchanged() {
        let nasty = "a b; echo HACK | $(1+1) ' \u{2019} \" $env:PATH `n";
        let values = Placeholders {
            file: None,
            selection: nasty,
        };
        let line = expand("Write-Output {auswahl}", Shell::PowerShell, &values).unwrap();
        let (out, _, finished) = collect(Shell::PowerShell, &line);
        assert_eq!(finished.code, Some(0));
        assert_eq!(out.trim_end(), nasty);
    }

    #[test]
    fn stdout_stderr_and_the_exit_code_come_back() {
        let (out, err, finished) =
            collect(Shell::Sh.effective(), "echo out&& echo err 1>&2 && exit 3");
        assert_eq!(out.trim_end(), "out");
        assert_eq!(err.trim_end(), "err");
        assert_eq!(finished.code, Some(3));
        assert!(!finished.cancelled);
    }

    #[cfg(unix)]
    #[test]
    fn cancelling_stops_the_shell_and_its_children() {
        let (sender, receiver) = mpsc::channel();
        // The child would hold the pipe open for a minute if it survived.
        let handle = thread::spawn(move || {
            run(
                Shell::Sh,
                "sleep 60 & sleep 60; echo never",
                &std::env::temp_dir(),
                |killer| {
                    sender.send(killer).unwrap();
                },
                |_, _| {},
            )
        });
        receiver.recv().unwrap().kill();
        let finished = handle.join().unwrap().unwrap();
        assert!(finished.cancelled);
        assert_eq!(finished.code, None);
    }
}
