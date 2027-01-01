//! One outstanding JSON-RPC request per worker. Keep blocking pipe IO on
//! its own thread so a child that stops reading OR writing cannot strand
//! the UI. A timed-out stream must be discarded, never reused or retried.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc::{self, Receiver, Sender},
    Arc,
};
use std::time::{Duration, Instant};

pub(super) type Generation = Arc<AtomicU64>;

pub(super) struct Worker {
    child: Child,
    request: Option<Sender<String>>,
    response: Receiver<io::Result<String>>,
    generation: Generation,
}

impl Worker {
    pub fn spawn(mut cmd: Command, generation: Generation) -> io::Result<Self> {
        // The JIT launcher may start a second process that inherits both
        // pipes. Own a private group so only our worker tree is cancelled.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        // Stdio RPC reserves stdout. Keep diagnostics in the isolated
        // capture log so a worker startup error is actionable immediately.
        let diagnostics = if std::env::var_os("SOLID_CAPTURE_ROOT").is_some() {
            Stdio::inherit()
        } else {
            Stdio::null()
        };
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(diagnostics)
            .spawn()?;
        let mut input = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("无引擎输入管道"))?;
        let mut output = BufReader::new(
            child
                .stdout
                .take()
                .ok_or_else(|| io::Error::other("无引擎输出管道"))?,
        );
        let (tx, commands) = mpsc::channel::<String>();
        let (results, response) = mpsc::sync_channel(1);
        let worker = Self {
            child,
            request: Some(tx),
            response,
            generation,
        };
        std::thread::Builder::new()
            .name("studio-engine-io".into())
            .spawn(move || {
                while let Ok(command) = commands.recv() {
                    let result = (|| {
                        writeln!(input, "{command}")?;
                        input.flush()?;
                        let mut line = String::new();
                        if (&mut output).take(64 * 1024 * 1024).read_line(&mut line)? == 0 || !line.ends_with('\n') {
                            return Err(io::Error::new(
                                io::ErrorKind::UnexpectedEof,
                                "引擎已退出或响应不完整",
                            ));
                        }
                        Ok(line)
                    })();
                    let failed = result.is_err();
                    if results.send(result).is_err() || failed {
                        break;
                    }
                }
            })?;
        Ok(worker)
    }
    pub fn exited(&mut self) -> io::Result<bool> {
        Ok(self.child.try_wait()?.is_some())
    }
    pub fn exchange(&self, msg: &str, timeout: Duration) -> io::Result<String> {
        self.exchange_for(msg, timeout, None)
    }

    pub fn exchange_for(&self, msg: &str, timeout: Duration, epoch: Option<u64>) -> io::Result<String> {
        self.exchange_until(msg, timeout, epoch, None)
    }

    pub fn exchange_until(
        &self,
        msg: &str,
        timeout: Duration,
        epoch: Option<u64>,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> io::Result<String> {
        let start = Instant::now();
        let valid = || {
            if cancel.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "已取消修复"));
            }
            let actual = self.generation.load(Ordering::Acquire);
            if actual == 0 || epoch.is_some_and(|expected| actual != expected) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "工作区已切换"));
            }
            Ok(())
        };
        valid()?;
        self.request
            .as_ref()
            .ok_or_else(|| io::Error::other("引擎已关闭"))?
            .send(msg.to_owned())
            .map_err(|_| io::Error::other("引擎输入已中断"))?;
        loop {
            valid()?;
            let left = timeout.saturating_sub(start.elapsed());
            if left.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("引擎响应超时（{} 秒），操作未确认", timeout.as_secs()),
                ));
            }
            match self.response.recv_timeout(left.min(Duration::from_millis(150))) {
                Ok(reply) => { valid()?; return reply; }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(io::Error::other("引擎输出已中断")),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Close stdin and give an idle worker time to exit normally.
        self.request.take();
        for _ in 0..10 {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        terminate(&mut self.child);
    }
}

/// The owning thread is the only thread which waits or signals. Until it
/// reaps the leader the process-group identifier cannot be recycled.
pub(super) fn terminate(child: &mut Child) {
    if !matches!(child.try_wait(), Ok(None)) { return; }
    #[cfg(unix)]
    if child.id() > 1 {
        let _ = Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{}",child.id())])
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Drain pipes concurrently. Cancellation never signals a numeric PID from
/// another thread and a child cannot block while filling stdout or stderr.
pub(super) fn chat_output(mut child: Child, cancel: Receiver<()>) -> io::Result<Option<std::process::Output>> {
    fn drain(mut reader: impl Read + Send + 'static) -> io::Result<Receiver<Vec<u8>>> {
        let (tx,rx) = mpsc::channel();
        std::thread::Builder::new().name("octos-output".into()).spawn(move || {
            let mut bytes = Vec::new();
            let mut buf = [0; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 { break; }
                bytes.extend_from_slice(&buf[..n.min((1024usize * 1024).saturating_sub(bytes.len()))]);
            }
            let _ = tx.send(bytes);
        })?;
        Ok(rx)
    }
    let pipes = (|| -> io::Result<_> {
        Ok((drain(child.stdout.take().ok_or_else(||io::Error::other("missing stdout"))?)?,
            drain(child.stderr.take().ok_or_else(||io::Error::other("missing stderr"))?)?))
    })();
    let (out,err) = pipes.map_err(|e|{terminate(&mut child);e})?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let read = |rx: Receiver<Vec<u8>>| rx.recv_timeout(Duration::from_secs(2))
                    .map_err(|_|io::Error::other("incomplete Octos output"));
                return Ok(Some(std::process::Output{status,stdout:read(out)?,stderr:read(err)?}));
            }
            Err(e) => { terminate(&mut child); return Err(e); }
            Ok(None) => {}
        }
        if started.elapsed() >= Duration::from_secs(45) {
            terminate(&mut child);
            return Err(io::Error::new(io::ErrorKind::TimedOut,"Octos timed out"));
        }
        if !matches!(cancel.recv_timeout(Duration::from_millis(50)),Err(mpsc::RecvTimeoutError::Timeout)) {
            terminate(&mut child);
            return Ok(None);
        }
    }
}

pub(super) fn budget(tool: &str) -> Duration {
    // A large part set, a cold JIT or a full delivery can legitimately
    // take longer than an interactive read. Allow an explicit site limit.
    let seconds = std::env::var("SOLID_MCP_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|s| (1..=86400).contains(s))
        .unwrap_or(match tool {
            "initialize" | "tools/list" => 120,
            "export_process_deliverables"
            | "fea_analyze_load"
            | "mdo_recommend_process_mix"
            | "assembly_simulate_contact_fit"
            | "assembly_verify_deformed_fit"
            | "octos_optimize_design" => 1200,
            _ => 300,
        });
    Duration::from_secs(seconds)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    fn fake(script: &str) -> Worker {
        let mut cmd = Command::new("/bin/sh");
        cmd.args(["-c", script]);
        Worker::spawn(cmd, Arc::new(AtomicU64::new(1))).unwrap()
    }
    #[test]
    fn epoch_change_preempts_a_pending_call() {
        let worker = fake("read line; exec /bin/sleep 12");
        let generation = worker.generation.clone();
        let advance = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(90));
            generation.store(2,Ordering::Release);
        });
        let start = Instant::now();
        let result = worker.exchange_for("old project", Duration::from_secs(1200), Some(1));
        assert_eq!(result.unwrap_err().kind(),io::ErrorKind::Interrupted);
        assert!(start.elapsed()<Duration::from_secs(3));
        advance.join().unwrap();
    }

    #[test]
    fn stuck_pipe_and_incomplete_reply_do_not_claim_a_receipt() {
        let start = Instant::now();
        let mut worker = fake("read line; echo ok; exec /bin/sleep 12");
        assert_eq!(worker.exchange("first", Duration::from_secs(2)).unwrap(), "ok\n");
        assert!(!worker.exited().unwrap());
        let err = worker.exchange("second", Duration::from_millis(140)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        drop(worker);
        let blocked = fake("exec /bin/sleep 12");
        assert_eq!(
            blocked
                .exchange(&"x".repeat(4 * 1024 * 1024), Duration::from_millis(150))
                .unwrap_err()
                .kind(),
            io::ErrorKind::TimedOut
        );
        drop(blocked);
        let ended = fake("read line; printf 'partial'");
        assert_eq!(
            ended.exchange("go", Duration::from_secs(2)).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        let stopped = fake("exec /bin/sleep 12");
        stopped.generation.store(0, Ordering::Release);
        assert_eq!(
            stopped.exchange("go", Duration::from_secs(4)).unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        drop(stopped);
        assert!(start.elapsed() < Duration::from_secs(6));
    }
}
