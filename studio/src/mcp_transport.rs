//! One outstanding JSON-RPC request per worker. Keep blocking pipe IO on
//! its own thread so a child that stops reading OR writing cannot strand
//! the UI. A timed-out stream must be discarded, never reused or retried.
use std::io::{self, BufRead, BufReader, Write};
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
                        if output.read_line(&mut line)? == 0 || !line.ends_with('\n') {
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
        let start = Instant::now();
        self.request
            .as_ref()
            .ok_or_else(|| io::Error::other("引擎已关闭"))?
            .send(msg.to_owned())
            .map_err(|_| io::Error::other("引擎输入已中断"))?;
        loop {
            if self.generation.load(Ordering::Acquire) == 0 {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "工作区已退出"));
            }
            let left = timeout.saturating_sub(start.elapsed());
            if left.is_zero() {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("引擎响应超时（{} 秒），操作未确认", timeout.as_secs()),
                ));
            }
            match self.response.recv_timeout(left.min(Duration::from_millis(150))) {
                Ok(reply) => return reply,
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
        // The process-group id is the unreaped child's id, and cannot be
        // recycled while we own it. Never signal Studio's process group.
        #[cfg(unix)]
        {
            let group = self.child.id();
            if group > 1 {
                let _ = Command::new("/bin/kill")
                    .args(["-KILL", "--", &format!("-{group}")])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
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
