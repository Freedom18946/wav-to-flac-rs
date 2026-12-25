use std::io::{self, Read, Seek, SeekFrom};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(crate) struct Deadline {
    start: Instant,
    limit: Option<Duration>,
}

impl Deadline {
    pub(crate) fn new(limit: Option<Duration>) -> Self {
        Self {
            start: Instant::now(),
            limit,
        }
    }

    pub(crate) fn check(self) -> io::Result<()> {
        if self.remaining() == Some(Duration::ZERO) {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "已达到单文件处理期限",
            ));
        }
        Ok(())
    }

    fn remaining(self) -> Option<Duration> {
        self.limit
            .map(|limit| limit.saturating_sub(self.start.elapsed()))
    }
}

pub(crate) fn ffmpeg() -> Command {
    let mut command = Command::new("ffmpeg");
    command.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-xerror"]);
    command
}

pub(crate) fn run(
    command: &mut Command,
    deadline: Deadline,
    capture_stdout: bool,
) -> Result<String, String> {
    const LOG_LIMIT: u64 = 32 * 1024;
    const POLL_INTERVAL: Duration = Duration::from_millis(10);

    deadline.check().map_err(|e| e.to_string())?;
    // Files let FFmpeg complete even when it emits more than a pipe can hold.
    let mut diagnostics = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut output = capture_stdout
        .then(tempfile::tempfile)
        .transpose()
        .map_err(|e| e.to_string())?;
    let output_stream = match &output {
        Some(file) => Stdio::from(file.try_clone().map_err(|e| e.to_string())?),
        None => Stdio::null(),
    };
    let mut child = command
        .stdin(Stdio::null())
        .stdout(output_stream)
        .stderr(Stdio::from(
            diagnostics.try_clone().map_err(|e| e.to_string())?,
        ))
        .spawn()
        .map_err(|e| format!("启动 FFmpeg 失败: {e}"))?;

    let status = loop {
        let remaining = deadline.remaining();
        if remaining == Some(Duration::ZERO) {
            let _ = child.kill();
            child.wait().map_err(|e| format!("回收 FFmpeg 失败: {e}"))?;
            return Err("FFmpeg 超时，已达到单文件处理期限".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                thread::sleep(remaining.map_or(POLL_INTERVAL, |left| left.min(POLL_INTERVAL)))
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("等待 FFmpeg 失败: {err}"));
            }
        }
    };

    if status.success() {
        let Some(output) = &mut output else {
            return Ok(String::new());
        };
        output.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        let mut text = String::new();
        output
            .take(LOG_LIMIT + 1)
            .read_to_string(&mut text)
            .map_err(|e| e.to_string())?;
        if text.len() as u64 > LOG_LIMIT {
            return Err("FFmpeg 校验输出超出预期大小".into());
        }
        return Ok(text);
    }

    let length = diagnostics.metadata().map_err(|e| e.to_string())?.len();
    diagnostics
        .seek(SeekFrom::Start(length.saturating_sub(LOG_LIMIT)))
        .map_err(|e| e.to_string())?;
    let mut buffer = Vec::new();
    diagnostics
        .take(LOG_LIMIT)
        .read_to_end(&mut buffer)
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buffer);
    if text.trim().is_empty() {
        Err(format!("FFmpeg 非零退出: {status}"))
    } else {
        Err(format!("FFmpeg 非零退出 ({status}): {}", text.trim()))
    }
}
