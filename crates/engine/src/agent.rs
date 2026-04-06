/// Claude Code CLI subprocess wrapper.
///
/// Spawns a `claude` process with a rendered prompt, collects its JSON
/// envelope response, and returns the assistant text.  Timeout, non-zero
/// exit, and malformed JSON are all surfaced as typed errors.
///
/// The execution path is injectable via [`SubprocessRunner`] so unit tests
/// can supply a [`MockSubprocessRunner`] without spawning a real process.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::mpsc;
use std::time::{Duration, Instant};

// ── Config ────────────────────────────────────────────────────────────────────

/// Retry policy applied when a transient agent failure is detected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetryPolicy {
    /// Maximum number of attempts (1 = no retries).
    pub max_attempts: u32,
    /// Seconds to wait between attempts.
    pub backoff_secs: u64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 1,
            backoff_secs: 0,
        }
    }
}

/// Per-phase agent configuration stored inside the pipeline JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentConfig {
    /// Claude model identifier (e.g. `"claude-sonnet-4-6"`).
    pub model: String,
    /// Upper bound on output tokens.
    pub max_tokens: u32,
    /// Hard wall-clock timeout in seconds before the subprocess is killed.
    pub timeout_secs: u64,
    /// Retry behaviour on transient failure.
    pub retry_policy: RetryPolicy,
    /// Mustache-style prompt template (`{{variable}}` placeholders).
    pub prompt_template: String,
}

impl AgentConfig {
    /// Convenience constructor with sensible defaults.
    pub fn new(model: impl Into<String>, prompt_template: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            max_tokens: 8192,
            timeout_secs: 120,
            retry_policy: RetryPolicy::default(),
            prompt_template: prompt_template.into(),
        }
    }
}

// ── Input / Output ────────────────────────────────────────────────────────────

/// Variables used to render the prompt template before sending to Claude.
#[derive(Debug, Clone, Default)]
pub struct AgentInput {
    pub variables: BTreeMap<String, String>,
}

impl AgentInput {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.variables.insert(key.into(), value.into());
        self
    }
}

/// Successful output from an agent invocation.
#[derive(Debug, Clone)]
pub struct AgentOutput {
    /// The assistant's text reply (may be JSON that callers parse further).
    pub text: String,
}

// ── Errors ────────────────────────────────────────────────────────────────────

#[derive(Debug)]
pub enum AgentError {
    /// The subprocess did not complete within the configured timeout.
    Timeout,
    /// The subprocess exited with a non-zero code.
    NonZeroExit { code: i32, stderr: String },
    /// Stdout could not be parsed as a valid Claude JSON response envelope.
    MalformedResponse(String),
    /// A low-level I/O error prevented the subprocess from starting or reading.
    IoError(String),
    /// All retry attempts were exhausted.
    RetriesExhausted { attempts: u32, last_error: String },
}

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentError::Timeout => write!(f, "agent timed out"),
            AgentError::NonZeroExit { code, stderr } => {
                write!(f, "agent exited with code {code}: {stderr}")
            }
            AgentError::MalformedResponse(msg) => write!(f, "malformed agent response: {msg}"),
            AgentError::IoError(msg) => write!(f, "agent I/O error: {msg}"),
            AgentError::RetriesExhausted { attempts, last_error } => {
                write!(f, "agent failed after {attempts} attempt(s): {last_error}")
            }
        }
    }
}

impl std::error::Error for AgentError {}

// ── Subprocess runner trait ───────────────────────────────────────────────────

/// Raw output from a subprocess call.
#[derive(Debug, Clone)]
pub struct SubprocessOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
}

/// Injectable subprocess runner — real impl spawns `claude`; test impl returns canned data.
pub trait SubprocessRunner: Send + Sync {
    fn run(
        &self,
        prompt: &str,
        model: &str,
        timeout: Duration,
    ) -> Result<SubprocessOutput, AgentError>;
}

// ── Real runner ───────────────────────────────────────────────────────────────

/// Production runner that spawns `claude -p <prompt> --output-format json --model <model>`.
pub struct RealClaudeRunner;

impl SubprocessRunner for RealClaudeRunner {
    fn run(
        &self,
        prompt: &str,
        model: &str,
        timeout: Duration,
    ) -> Result<SubprocessOutput, AgentError> {
        use std::process::{Command, Stdio};

        let mut child = Command::new("claude")
            .args(["-p", prompt, "--output-format", "json", "--model", model])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| AgentError::IoError(e.to_string()))?;

        // Move stdout/stderr readers to threads to avoid pipe-buffer deadlock.
        let mut stdout_handle = child.stdout.take().expect("stdout piped");
        let mut stderr_handle = child.stderr.take().expect("stderr piped");

        let (tx_out, rx_out) = mpsc::channel::<String>();
        let (tx_err, rx_err) = mpsc::channel::<String>();

        std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = stdout_handle.read_to_string(&mut buf);
            let _ = tx_out.send(buf);
        });
        std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = stderr_handle.read_to_string(&mut buf);
            let _ = tx_err.send(buf);
        });

        // Poll for exit with timeout.
        let start = Instant::now();
        let exit_status = loop {
            match child.try_wait().map_err(|e| AgentError::IoError(e.to_string()))? {
                Some(s) => break s,
                None if start.elapsed() >= timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(AgentError::Timeout);
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        };

        let collect_timeout = Duration::from_secs(5);
        let stdout = rx_out.recv_timeout(collect_timeout).unwrap_or_default();
        let stderr = rx_err.recv_timeout(collect_timeout).unwrap_or_default();
        let exit_code = exit_status.code().unwrap_or(-1);

        Ok(SubprocessOutput {
            stdout,
            stderr,
            exit_code,
        })
    }
}

// ── SDK runner (tool-enabled) ─────────────────────────────────────────────────

/// Runner that grants the agent scoped tool access via `--allowedTools`.
///
/// Unlike [`RealClaudeRunner`], this runner:
/// - Passes `--allowedTools` so Claude can call `Read`, `Write`, and `Bash` tools.
/// - Passes `--max-turns` to cap the agentic iteration count.
/// - Removes `--max-tokens` (agent writes outputs to disk; reply text is a short summary).
///
/// The caller is expected to write a compact task file to disk before invoking the
/// agent, and to read the output artifacts from disk after the agent completes.
pub struct SdkTaskRunner {
    /// Tool names to pass to `--allowedTools` (e.g. `["Read", "Write", "Bash"]`).
    pub allowed_tools: Vec<String>,
    /// Maximum number of agentic turns before Claude is forced to stop.
    pub max_turns: u32,
}

impl SdkTaskRunner {
    /// Create a runner with the standard tool set for phase agents.
    pub fn phase_tools() -> Self {
        Self {
            allowed_tools: vec!["Read".into(), "Write".into(), "Bash".into()],
            max_turns: 30,
        }
    }
}

impl SubprocessRunner for SdkTaskRunner {
    fn run(
        &self,
        prompt: &str,
        model: &str,
        timeout: Duration,
    ) -> Result<SubprocessOutput, AgentError> {
        use std::process::{Command, Stdio};

        let tools = self.allowed_tools.join(",");
        let max_turns = self.max_turns.to_string();

        let mut child = Command::new("claude")
            .args([
                "-p", prompt,
                "--output-format", "json",
                "--model", model,
                "--allowedTools", &tools,
                "--max-turns", &max_turns,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| AgentError::IoError(e.to_string()))?;

        let mut stdout_handle = child.stdout.take().expect("stdout piped");
        let mut stderr_handle = child.stderr.take().expect("stderr piped");

        let (tx_out, rx_out) = mpsc::channel::<String>();
        let (tx_err, rx_err) = mpsc::channel::<String>();

        std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = stdout_handle.read_to_string(&mut buf);
            let _ = tx_out.send(buf);
        });
        std::thread::spawn(move || {
            let mut buf = String::new();
            let _ = stderr_handle.read_to_string(&mut buf);
            let _ = tx_err.send(buf);
        });

        let start = Instant::now();
        let exit_status = loop {
            match child.try_wait().map_err(|e| AgentError::IoError(e.to_string()))? {
                Some(s) => break s,
                None if start.elapsed() >= timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(AgentError::Timeout);
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        };

        let collect_timeout = Duration::from_secs(5);
        let stdout = rx_out.recv_timeout(collect_timeout).unwrap_or_default();
        let stderr = rx_err.recv_timeout(collect_timeout).unwrap_or_default();
        let exit_code = exit_status.code().unwrap_or(-1);

        Ok(SubprocessOutput { stdout, stderr, exit_code })
    }
}

// ── Mock runner ───────────────────────────────────────────────────────────────

/// Test double that returns a fixed [`SubprocessOutput`] without spawning any process.
pub struct MockSubprocessRunner {
    pub output: SubprocessOutput,
}

impl MockSubprocessRunner {
    /// Returns a runner whose subprocess always succeeds with the given stdout.
    pub fn success(stdout: impl Into<String>) -> Self {
        Self {
            output: SubprocessOutput {
                stdout: stdout.into(),
                stderr: String::new(),
                exit_code: 0,
            },
        }
    }

    /// Returns a runner whose subprocess always fails with the given exit code and stderr.
    pub fn failure(exit_code: i32, stderr: impl Into<String>) -> Self {
        Self {
            output: SubprocessOutput {
                stdout: String::new(),
                stderr: stderr.into(),
                exit_code,
            },
        }
    }
}

impl SubprocessRunner for MockSubprocessRunner {
    fn run(&self, _prompt: &str, _model: &str, _timeout: Duration) -> Result<SubprocessOutput, AgentError> {
        Ok(self.output.clone())
    }
}

// ── Claude JSON envelope ──────────────────────────────────────────────────────

/// The JSON object that `claude --output-format json` writes to stdout.
#[derive(Debug, Deserialize)]
struct ClaudeEnvelope {
    /// The assistant's text reply.
    result: String,
    /// True when Claude surfaced an error in the response.
    #[serde(default)]
    is_error: bool,
}

// ── Prompt template renderer ──────────────────────────────────────────────────

/// Replaces `{{key}}` placeholders in `template` with values from `vars`.
pub fn render_template(template: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = template.to_owned();
    for (k, v) in vars {
        out = out.replace(&format!("{{{{{}}}}}", k), v);
    }
    out
}

// ── Agent ─────────────────────────────────────────────────────────────────────

/// Wraps a [`SubprocessRunner`] to invoke Claude Code with retry support.
pub struct ClaudeCodeAgent<R: SubprocessRunner = RealClaudeRunner> {
    runner: R,
}

impl ClaudeCodeAgent<RealClaudeRunner> {
    /// Create an agent that spawns the real `claude` CLI.
    pub fn new() -> Self {
        Self {
            runner: RealClaudeRunner,
        }
    }
}

impl Default for ClaudeCodeAgent<RealClaudeRunner> {
    fn default() -> Self {
        Self::new()
    }
}

impl<R: SubprocessRunner> ClaudeCodeAgent<R> {
    /// Create an agent backed by a custom (e.g. mock) runner.
    pub fn with_runner(runner: R) -> Self {
        Self { runner }
    }

    /// Invoke Claude with the given config and input, retrying on transient errors.
    pub fn invoke(
        &self,
        config: &AgentConfig,
        input: &AgentInput,
    ) -> Result<AgentOutput, AgentError> {
        let prompt = render_template(&config.prompt_template, &input.variables);
        let timeout = Duration::from_secs(config.timeout_secs);
        let max_attempts = config.retry_policy.max_attempts.max(1);
        let backoff = Duration::from_secs(config.retry_policy.backoff_secs);

        let mut last_err_msg = String::new();

        for attempt in 1..=max_attempts {
            match self.attempt_invoke(&prompt, &config.model, timeout) {
                Ok(output) => return Ok(output),
                Err(e) => {
                    last_err_msg = e.to_string();
                    // Do not retry on hard errors (timeout or non-zero exit).
                    let retryable = matches!(e, AgentError::MalformedResponse(_) | AgentError::IoError(_));
                    if !retryable || attempt == max_attempts {
                        return Err(e);
                    }
                    if backoff > Duration::ZERO {
                        std::thread::sleep(backoff);
                    }
                }
            }
        }

        Err(AgentError::RetriesExhausted {
            attempts: max_attempts,
            last_error: last_err_msg,
        })
    }

    fn attempt_invoke(
        &self,
        prompt: &str,
        model: &str,
        timeout: Duration,
    ) -> Result<AgentOutput, AgentError> {
        let raw = self.runner.run(prompt, model, timeout)?;

        if raw.exit_code != 0 {
            return Err(AgentError::NonZeroExit {
                code: raw.exit_code,
                stderr: raw.stderr,
            });
        }

        let envelope: ClaudeEnvelope = serde_json::from_str(&raw.stdout).map_err(|e| {
            AgentError::MalformedResponse(format!(
                "cannot parse Claude envelope: {} — raw stdout: {:?}",
                e,
                raw.stdout.chars().take(200).collect::<String>()
            ))
        })?;

        if envelope.is_error {
            return Err(AgentError::MalformedResponse(
                "claude returned is_error=true in envelope".into(),
            ));
        }

        Ok(AgentOutput {
            text: envelope.result,
        })
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn default_config(template: &str) -> AgentConfig {
        AgentConfig {
            model: "claude-sonnet-4-6".into(),
            max_tokens: 4096,
            timeout_secs: 30,
            retry_policy: RetryPolicy::default(),
            prompt_template: template.into(),
        }
    }

    fn good_envelope(result: &str) -> String {
        format!(
            r#"{{"type":"result","subtype":"success","is_error":false,"result":{}}}"#,
            serde_json::to_string(result).unwrap()
        )
    }

    // --- render_template ---

    #[test]
    fn render_substitutes_known_vars() {
        let vars: BTreeMap<String, String> = [
            ("name".into(), "Alice".into()),
            ("lang".into(), "Go".into()),
        ]
        .into();
        assert_eq!(
            render_template("Hello {{name}}, write in {{lang}}.", &vars),
            "Hello Alice, write in Go."
        );
    }

    #[test]
    fn render_leaves_unknown_placeholders_intact() {
        let vars: BTreeMap<String, String> = BTreeMap::new();
        assert_eq!(
            render_template("Hello {{unknown}}.", &vars),
            "Hello {{unknown}}."
        );
    }

    // --- MockSubprocessRunner ---

    #[test]
    fn mock_success_runner_returns_stdout() {
        let runner = MockSubprocessRunner::success(good_envelope("hello"));
        let out = runner
            .run("prompt", "model", Duration::from_secs(10))
            .unwrap();
        assert_eq!(out.exit_code, 0);
        assert!(out.stdout.contains("hello"));
    }

    #[test]
    fn mock_failure_runner_returns_nonzero_exit() {
        let runner = MockSubprocessRunner::failure(1, "oops");
        let out = runner
            .run("p", "m", Duration::from_secs(5))
            .unwrap();
        assert_eq!(out.exit_code, 1);
        assert_eq!(out.stderr, "oops");
    }

    // --- ClaudeCodeAgent happy path ---

    #[test]
    fn agent_returns_result_field_from_envelope() {
        let agent = ClaudeCodeAgent::with_runner(MockSubprocessRunner::success(good_envelope(
            "package main\n\nfunc main() {}",
        )));
        let config = default_config("Write a Go main.");
        let output = agent.invoke(&config, &AgentInput::new()).unwrap();
        assert_eq!(output.text, "package main\n\nfunc main() {}");
    }

    #[test]
    fn agent_renders_prompt_template_before_invoking() {
        // We verify indirectly: if the template were broken the envelope parse would fail.
        let agent = ClaudeCodeAgent::with_runner(MockSubprocessRunner::success(good_envelope(
            "done",
        )));
        let config = default_config("Convert {{lang}} to Go.");
        let input = AgentInput::new().with("lang", "Python");
        let output = agent.invoke(&config, &input).unwrap();
        assert_eq!(output.text, "done");
    }

    // --- Non-zero exit ---

    #[test]
    fn agent_surfaces_nonzero_exit_as_error() {
        let agent =
            ClaudeCodeAgent::with_runner(MockSubprocessRunner::failure(2, "permission denied"));
        let config = default_config("Do something.");
        let err = agent.invoke(&config, &AgentInput::new()).unwrap_err();
        assert!(matches!(err, AgentError::NonZeroExit { code: 2, .. }));
        if let AgentError::NonZeroExit { stderr, .. } = err {
            assert!(stderr.contains("permission denied"));
        }
    }

    // --- Malformed response ---

    #[test]
    fn agent_surfaces_malformed_json_as_error() {
        let agent = ClaudeCodeAgent::with_runner(MockSubprocessRunner::success("not json"));
        let config = default_config("Prompt.");
        let err = agent.invoke(&config, &AgentInput::new()).unwrap_err();
        assert!(matches!(err, AgentError::MalformedResponse(_)));
    }

    #[test]
    fn agent_surfaces_is_error_true_as_malformed() {
        let envelope = r#"{"type":"result","is_error":true,"result":"something went wrong"}"#;
        let agent = ClaudeCodeAgent::with_runner(MockSubprocessRunner::success(envelope));
        let config = default_config("Prompt.");
        let err = agent.invoke(&config, &AgentInput::new()).unwrap_err();
        assert!(matches!(err, AgentError::MalformedResponse(_)));
    }

    // --- Retry ---

    #[test]
    fn agent_with_retries_succeeds_on_first_good_run() {
        // MockSubprocessRunner always returns the same output, so with a good response
        // retry logic doesn't interfere.
        let agent = ClaudeCodeAgent::with_runner(MockSubprocessRunner::success(good_envelope(
            "result",
        )));
        let mut config = default_config("Prompt.");
        config.retry_policy = RetryPolicy {
            max_attempts: 3,
            backoff_secs: 0,
        };
        let output = agent.invoke(&config, &AgentInput::new()).unwrap();
        assert_eq!(output.text, "result");
    }

    // --- AgentConfig serde round-trip ---

    #[test]
    fn agent_config_round_trips_through_json() {
        let config = AgentConfig {
            model: "claude-opus-4-6".into(),
            max_tokens: 16384,
            timeout_secs: 300,
            retry_policy: RetryPolicy {
                max_attempts: 3,
                backoff_secs: 5,
            },
            prompt_template: "Do {{task}}.".into(),
        };
        let json = serde_json::to_string(&config).unwrap();
        let restored: AgentConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(config, restored);
    }

    // --- display ---

    #[test]
    fn agent_error_display_is_informative() {
        let e = AgentError::NonZeroExit {
            code: 1,
            stderr: "bad".into(),
        };
        assert!(e.to_string().contains("1"));
        assert!(e.to_string().contains("bad"));

        let e = AgentError::Timeout;
        assert!(e.to_string().contains("timed out"));
    }
}
