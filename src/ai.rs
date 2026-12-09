//! AI commit-message generation for the Merge side bar.
//!
//! The prompt contains only the staged diff of the current repository and the
//! text already in the composer. Generation uses the signed-in Claude Code or
//! Codex CLI through the host's approved process API; the model never needs a
//! key in this plugin and runs without tools, MCP servers or project settings.

use openidea_plugin::host::{self, Command};
use openidea_plugin::{Error, Project};

/// The CLI backend a user chose in Settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Claude,
    Codex,
}

impl Backend {
    pub fn from_setting() -> Self {
        match host::setting_string("backend").as_deref() {
            Some("codex") => Self::Codex,
            _ => Self::Claude,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "Codex",
        }
    }

    fn program(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    fn capability(self) -> &'static str {
        match self {
            Self::Claude => "process:claude",
            Self::Codex => "process:codex",
        }
    }

    fn denied_message(self) -> String {
        format!(
            "{} is not allowed. Grant {} to Merge in Settings › Plugins.",
            self.label(),
            self.capability()
        )
    }
}

/// Message style and prompt limits from Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub style: String,
    pub language: String,
    pub body: String,
    pub max_diff_bytes: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            style: "conventional".into(),
            language: "English".into(),
            body: "auto".into(),
            max_diff_bytes: 64 * 1024,
        }
    }
}

impl Options {
    pub fn from_settings() -> Self {
        let mut options = Self::default();
        if let Some(style) = host::setting_string("style") {
            options.style = style;
        }
        if let Some(language) = host::setting_string("language") {
            options.language = language;
        }
        if let Some(body) = host::setting_string("body") {
            options.body = body;
        }
        if let Some(kb) = host::setting_number("maxDiffKb") {
            let kb = kb.clamp(4.0, 1024.0) as usize;
            options.max_diff_bytes = kb * 1024;
        }
        options
    }
}

/// One staged file as it is described to the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub index: char,
    pub path: String,
    pub old_path: Option<String>,
    pub diff: Option<String>,
}

pub const SYSTEM: &str = "You write git commit messages. Reply with the commit message only: \
no preamble, no explanation, no quotes and no code fences.";

fn status_letter(index: char) -> &'static str {
    match index {
        'A' => "A",
        'D' => "D",
        'R' => "R",
        'C' => "C",
        'T' => "T",
        'M' => "M",
        _ => "?",
    }
}

/// Cut at a UTF-8 boundary; a model prompt must always be valid UTF-8.
fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Build the user prompt: rules, the author's hint, the file list and the diff.
pub fn build(hint: &str, changes: &[Change], opts: &Options) -> String {
    let mut prompt = String::from("Write the commit message for the changes below.\n\nRules:\n");
    let language = opts.language.trim();
    let language = if language.is_empty() {
        "English"
    } else {
        language
    };
    prompt.push_str(&format!("- Write it in {language}.\n"));
    match opts.style.as_str() {
        "plain" => prompt.push_str(
            "- Subject line: a short summary in the imperative mood (\"Add\", not \"Added\").\n",
        ),
        "gitmoji" => prompt.push_str(
            "- Subject line: start with the one gitmoji that fits best, then a space and a short summary in the imperative mood.\n",
        ),
        _ => prompt.push_str(
            "- Follow Conventional Commits: `type(scope): subject`, with a type such as feat, fix, docs, refactor, test or chore. The scope is optional; the subject starts lowercase and uses the imperative mood.\n",
        ),
    }
    prompt.push_str("- The subject line is at most 72 characters and has no final period.\n");
    match opts.body.as_str() {
        "never" => prompt.push_str("- Write the subject line only, no body.\n"),
        "always" => prompt.push_str(
            "- After a blank line, add a body that explains what changed and why, wrapped at 72 columns.\n",
        ),
        _ => prompt.push_str(
            "- Add a body (after a blank line, wrapped at 72 columns) only when the change is not obvious from the subject.\n",
        ),
    }
    prompt.push_str("- Base it only on the diff. Do not invent issue numbers, names or reasons.\n");

    let hint = hint.trim();
    if !hint.is_empty() {
        prompt.push_str(&format!(
            "\nThe author already wrote this in the message box. Treat it as notes on the intent and keep what it says, rewritten to follow the rules:\n<<<\n{hint}\n>>>\n"
        ));
    }

    prompt.push_str("\nStaged files:\n");
    for change in changes {
        match &change.old_path {
            Some(old) => prompt.push_str(&format!(
                "{} {} -> {}\n",
                status_letter(change.index),
                old,
                change.path
            )),
            None => prompt.push_str(&format!(
                "{} {}\n",
                status_letter(change.index),
                change.path
            )),
        }
    }

    prompt.push_str("\nDiff:\n```diff\n");
    let mut left = opts.max_diff_bytes.max(1024);
    let mut skipped = 0usize;
    let mut cut_any = false;
    for change in changes {
        let Some(diff) = change.diff.as_deref() else {
            prompt.push_str(&format!("# {}: binary file\n", change.path));
            continue;
        };
        if left == 0 {
            skipped += 1;
            continue;
        }
        let part = cut(diff, left);
        cut_any |= part.len() < diff.len();
        prompt.push_str(part);
        if !part.ends_with('\n') {
            prompt.push('\n');
        }
        left -= part.len();
    }
    prompt.push_str("```\n");
    if cut_any || skipped > 0 {
        prompt.push_str("(The diff was cut to fit");
        if skipped > 0 {
            prompt.push_str(&format!(
                "; {skipped} more file(s) are only in the list above"
            ));
        }
        prompt.push_str(".)\n");
    }
    prompt
}

/// Strip fences, labels, quotes and redundant blank lines from an answer.
pub fn clean(answer: &str) -> String {
    let mut text = answer.trim().replace("\r\n", "\n");
    if text.starts_with("```") {
        let mut lines: Vec<&str> = text.lines().collect();
        lines.remove(0);
        if lines
            .last()
            .is_some_and(|line| line.trim_start().starts_with("```"))
        {
            lines.pop();
        }
        text = lines.join("\n").trim().to_owned();
    }
    for label in [
        "Commit message:",
        "commit message:",
        "Commit Message:",
        "Message:",
    ] {
        if let Some(rest) = text.strip_prefix(label) {
            text = rest.trim().to_owned();
        }
    }
    for (open, close) in [("\"", "\""), ("'", "'"), ("`", "`")] {
        if text.len() >= 2
            && text.starts_with(open)
            && text.ends_with(close)
            && !text[1..text.len() - 1].contains(close)
        {
            text = text[1..text.len() - 1].trim().to_owned();
        }
    }
    let mut out: Vec<&str> = Vec::new();
    for line in text.lines().map(str::trim_end) {
        if line.is_empty() && out.last().is_some_and(|last| last.is_empty()) {
            continue;
        }
        out.push(line);
    }
    out.join("\n").trim().to_owned()
}

fn valid_model(model: &str) -> bool {
    !model.starts_with('-')
        && model.len() <= 128
        && model
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:/-[]@".contains(c))
}

/// A model name from Settings, or `None` to use the CLI's default. It is one
/// `--model=...` argument, so a setting cannot be read as another option.
fn model_arg(key: &str) -> Result<Option<String>, Error> {
    let model = host::setting_string(key).unwrap_or_default();
    let model = model.trim();
    if model.is_empty() {
        return Ok(None);
    }
    if !valid_model(model) {
        return Err(Error::Failed(format!(
            "The model name {model:?} is not valid: use letters, digits and . _ : / - [ ] @."
        )));
    }
    Ok(Some(format!("--model={model}")))
}

fn run_cli(
    program: &str,
    args: Vec<String>,
    stdin: &str,
    project: Option<&Project>,
) -> Result<String, Error> {
    let command = Command::new(program).args(args);
    let output = host::run_command(&command, project, Some(stdin))?;
    if output.status != Some(0) {
        let detail = if output.stderr.trim().is_empty() {
            output.stdout.trim()
        } else {
            output.stderr.trim()
        };
        let detail: String = detail.chars().take(600).collect();
        return Err(Error::Failed(match output.status {
            Some(code) => format!("{program} exited with code {code}: {detail}"),
            None => format!("{program} was stopped: {detail}"),
        }));
    }
    if output.stdout.trim().is_empty() {
        return Err(Error::Failed(format!(
            "{program} returned nothing. {}",
            output.stderr.trim()
        )));
    }
    Ok(output.stdout)
}

/// Print mode: no tools, no project settings, no MCP servers and no session.
fn claude(system: &str, user: &str, project: Option<&Project>) -> Result<String, Error> {
    let mut args: Vec<String> = [
        "-p",
        "--output-format",
        "text",
        "--tools",
        "",
        "--setting-sources",
        "user",
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--no-session-persistence",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    if let Some(model) = model_arg("claudeModel")? {
        args.push(model);
    }
    args.push("--append-system-prompt".to_owned());
    args.push(system.to_owned());
    run_cli(Backend::Claude.program(), args, user, project)
}

/// Ephemeral Codex run: no user config, rules, shell, images or subagents.
fn codex(system: &str, user: &str, project: Option<&Project>) -> Result<String, Error> {
    let mut args: Vec<String> = [
        "exec",
        "--skip-git-repo-check",
        "--sandbox",
        "read-only",
        "--ephemeral",
        "--ignore-user-config",
        "--ignore-rules",
        "-c",
        "features.shell_tool=false",
        "-c",
        "features.view_image=false",
        "-c",
        "features.multi_agent=false",
        "-c",
        "features.apps=false",
        "--color",
        "never",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    if let Some(model) = model_arg("codexModel")? {
        args.push(model);
    }
    args.push("-".to_owned());
    run_cli(
        Backend::Codex.program(),
        args,
        &format!("{system}\n\n{user}"),
        project,
    )
}

/// Ask the selected backend for a commit message.
pub fn ask(
    backend: Backend,
    system: &str,
    user: &str,
    project: Option<&Project>,
) -> Result<String, Error> {
    let result = match backend {
        Backend::Claude => claude(system, user, project),
        Backend::Codex => codex(system, user, project),
    };
    result.map_err(|error| match error {
        Error::Denied(_) => Error::Failed(backend.denied_message()),
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(path: &str, diff: &str) -> Change {
        Change {
            index: 'M',
            path: path.into(),
            old_path: None,
            diff: Some(diff.into()),
        }
    }

    #[test]
    fn prompt_uses_rules_hint_files_and_diff() {
        let opts = Options::default();
        let prompt = build(
            "fix login crash",
            &[change("src/login.rs", "@@ -1 +1 @@\n-a\n+b\n")],
            &opts,
        );
        assert!(prompt.contains("Conventional Commits"));
        assert!(prompt.contains("fix login crash"));
        assert!(prompt.contains("M src/login.rs"));
        assert!(prompt.contains("+b"));
    }

    #[test]
    fn prompt_reports_cut_diffs() {
        let opts = Options {
            max_diff_bytes: 1024,
            ..Options::default()
        };
        let big = "+".repeat(2000);
        let prompt = build("", &[change("a", &big), change("b", "+tail\n")], &opts);
        assert!(prompt.contains("The diff was cut to fit"));
        assert!(prompt.contains("1 more file(s)"));
        assert!(!prompt.contains("+tail"));
    }

    #[test]
    fn answer_is_cleaned_before_it_reaches_the_composer() {
        assert_eq!(clean("```\nfeat: add x\n```"), "feat: add x");
        assert_eq!(clean("Commit message: fix: y"), "fix: y");
        assert_eq!(clean("\"docs: z\""), "docs: z");
        assert_eq!(clean(" chore: bump\r\n"), "chore: bump");
    }

    #[test]
    fn model_names_cannot_become_cli_options() {
        assert!(valid_model("haiku"));
        assert!(valid_model("claude-haiku-4-5"));
        assert!(!valid_model("--danger"));
        assert!(!valid_model("model with spaces"));
    }

    #[test]
    fn backends_name_the_project_program() {
        assert_eq!(Backend::Claude.program(), "claude");
        assert_eq!(Backend::Codex.program(), "codex");
        assert_eq!(Backend::Claude.capability(), "process:claude");
        assert_eq!(Backend::Codex.capability(), "process:codex");
    }
}
