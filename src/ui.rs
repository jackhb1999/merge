//! The Merge commit side bar, rendered into a sandboxed HTML view body.
//!
//! Purely visual state (branch menu, group collapse, line selection, context
//! folding, word wrap) is handled by the page itself. Inline diffs arrive over
//! `openidea.onMessage`, so opening a file never reloads the frame.

mod shell;

use crate::git::{DiffKind, DiffLine, Entry, Hunk, PatchFile, Section};
use crate::highlight::{escape_html as esc, highlight};
use crate::i18n::Strings;

pub use shell::shell;

/// A file whose inline diff is currently expanded.
pub struct FileDiff<'a> {
    pub section: Section,
    pub path: &'a str,
    pub file: &'a PatchFile,
}

/// Options needed to render a single file's diff, also used for incremental
/// updates sent with `host::post_view_message`.
pub struct DiffOptions<'a> {
    pub strings: &'a Strings,
    pub word_wrap: bool,
}

pub struct RenderInput<'a> {
    pub strings: &'a Strings,
    pub branch: &'a str,
    pub branches: &'a [String],
    /// The remote branches in `remote/branch` form.
    pub remote_branches: &'a [String],
    /// The upstream of the current branch, when one is configured.
    pub upstream: Option<&'a str>,
    /// The pull branch chosen earlier for this repository and local branch.
    pub pull_selection: Option<&'a str>,
    /// The push branch chosen earlier for this repository and local branch.
    pub push_selection: Option<&'a str>,
    pub author: &'a str,
    pub entries: &'a [Entry],
    pub active_tab: &'a str,
    /// A file tab, when one is active: only that file's content is rendered.
    pub active_file: Option<(Section, String)>,
    pub expanded: &'a [(Section, String)],
    pub hide_whitespace: bool,
    pub word_wrap: bool,
    pub commands: &'a [String],
    pub error: Option<&'a str>,
}

/// The markup of one line of a diff.
///
/// The note about a missing final newline is a second element, so a line
/// stays one element and a chunk can end between two lines.
fn render_line(
    strings: &Strings,
    hunk_index: usize,
    line_index: usize,
    line: &DiffLine,
    path: &str,
) -> Vec<String> {
    let class = match line.kind {
        DiffKind::Add => "add",
        DiffKind::Remove => "remove",
        DiffKind::Context => "context",
        DiffKind::Meta => "meta",
    };
    let old = line.old_no.map(|n| n.to_string()).unwrap_or_default();
    let new = line.new_no.map(|n| n.to_string()).unwrap_or_default();
    let line_no = line.new_no.or(line.old_no).unwrap_or(0);
    // The CR of a CRLF file belongs to the content, but it would break the
    // line in the page.
    let text = line.content.strip_suffix('\r').unwrap_or(&line.content);
    let marked = highlight(text, path);
    let mut out = vec![format!(
        r#"<div class="dl {class}" data-line="{line_index}" data-hunk="{hunk_index}" data-line-no="{line_no}"><span class="ln">{old}</span><span class="ln">{new}</span><span class="mk">{mark}</span><span class="tx">{marked}</span></div>"#,
        mark = esc(&line.mark.to_string())
    )];
    if line.no_newline {
        // The file's last line has no newline: git says so below it.
        out.push(format!(
            r#"<div class="dl meta"><span class="ln"></span><span class="ln"></span><span class="mk">\</span><span class="tx">{}</span></div>"#,
            esc(strings.no_newline_at_eof)
        ));
    }
    out
}

/// The markup of one hunk, as a list of elements.
///
/// The elements are kept apart so that a big hunk can be split over several
/// messages: the page appends them in order and gets the same markup.
fn render_hunk(
    options: &DiffOptions<'_>,
    file: &FileDiff<'_>,
    hunk_index: usize,
    hunk: &Hunk,
) -> Vec<String> {
    let s = options.strings;
    let key = file.section.key();
    let path = esc(file.path);
    let mut out: Vec<String> = Vec::new();
    out.push(r#"<div class="hunk">"#.to_owned());

    // Only the two line numbers: no `diff --git` / `@@` headers are shown.
    let mut bar = String::from(r#"<div class="hunkbar">"#);
    bar.push_str(&format!(
        r#"<button class="disclose" data-act="copy-hunk" title="{copy}">⧉</button><span class="hn">{old} {new}</span><span class="spacer"></span>"#,
        copy = esc(s.copy),
        old = hunk.old_start,
        new = hunk.new_start
    ));
    let common = format!(r#"data-sec="{key}" data-path="{path}" data-hunk="{hunk_index}""#);
    if file.section == Section::Working {
        bar.push_str(&format!(
            r#"<button {common} data-act="stage-lines">{stage_selected}</button>"#,
            stage_selected = esc(s.stage_selected)
        ));
        bar.push_str(&format!(
            r#"<button {common} data-act="discard-hunk">{discard_hunk}</button>"#,
            discard_hunk = esc(s.discard_hunk)
        ));
        bar.push_str(&format!(
            r#"<button {common} data-act="stage-hunk">{stage_hunk}</button>"#,
            stage_hunk = esc(s.stage_hunk)
        ));
    } else {
        bar.push_str(&format!(
            r#"<button {common} data-act="unstage-hunk">{unstage_hunk}</button>"#,
            unstage_hunk = esc(s.unstage_hunk)
        ));
    }
    bar.push_str("</div>");
    out.push(bar);
    out.push(format!(
        r#"<div class="diff{wrap}">"#,
        wrap = if options.word_wrap { " wrap" } else { "" }
    ));
    if hunk.lines.is_empty() {
        out.push(format!(r#"<div class="empty">{}</div>"#, esc(s.no_changes)));
    }
    // Collapse runs of unchanged lines by default.
    let mut index = 0;
    while index < hunk.lines.len() {
        if hunk.lines[index].kind != DiffKind::Context {
            out.extend(render_line(
                s,
                hunk_index,
                index,
                &hunk.lines[index],
                file.path,
            ));
            index += 1;
            continue;
        }
        let start = index;
        while index < hunk.lines.len() && hunk.lines[index].kind == DiffKind::Context {
            index += 1;
        }
        let run = &hunk.lines[start..index];
        if run.len() > 3 {
            // The unchanged lines are not rendered with the diff: the page
            // asks for them when the user opens the block, so the diff of a
            // big file stays small.
            out.push(format!(
                r#"<div class="collapsed" data-expand-ctx data-sec="{key}" data-path="{path}" data-hunk="{hunk_index}" data-from="{start}" data-to="{index}">⋯ {} {}</div>"#,
                run.len(),
                esc(s.unchanged_lines)
            ));
            out.push(format!(
                r#"<div class="ctx-lines" data-from="{start}" data-to="{index}" hidden></div>"#
            ));
        } else {
            for (offset, line) in run.iter().enumerate() {
                out.extend(render_line(s, hunk_index, start + offset, line, file.path));
            }
        }
    }
    out.push("</div>".to_owned());
    out.push("</div>".to_owned());
    out
}

/// Escape text for the HTML body.
pub fn escape(text: &str) -> String {
    esc(text)
}

/// The markup of one file's inline diff, as a list of elements.
///
/// The elements are sent to the page one message at a time, so a diff that
/// does not fit in a single message is split over several.
pub fn render_inline_fragments(options: &DiffOptions<'_>, file: &FileDiff<'_>) -> Vec<String> {
    if file.file.hunks.is_empty() {
        return vec![format!(
            r#"<div class="hunk"><div class="empty">{}</div></div>"#,
            esc(options.strings.no_changes)
        )];
    }
    let mut out = Vec::new();
    for (index, hunk) in file.file.hunks.iter().enumerate() {
        out.extend(render_hunk(options, file, index, hunk));
    }
    out
}

/// The markup of the unchanged lines of a hunk.
///
/// The collapsed context is not part of the diff: the page asks for it when
/// the user opens the block, so the diff of a big file stays small.
pub fn render_context_lines(
    options: &DiffOptions<'_>,
    file: &FileDiff<'_>,
    hunk_index: usize,
    hunk: &Hunk,
    from: usize,
    to: usize,
) -> Vec<String> {
    let s = options.strings;
    let end = to.min(hunk.lines.len());
    let start = from.min(end);
    let mut out = Vec::new();
    for (offset, line) in hunk.lines[start..end].iter().enumerate() {
        out.extend(render_line(s, hunk_index, start + offset, line, file.path));
    }
    out
}

/// Pack the elements into chunks of at most `limit` bytes.
///
/// The page appends the chunks in order, so the result is the same markup as
/// the whole diff. No message is bigger than the limit, which keeps every
/// message below the size the IDE allows.
pub fn pack_chunks(fragments: Vec<String>, limit: usize) -> Vec<String> {
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    for fragment in fragments {
        if !current.is_empty() && current.len() + fragment.len() > limit {
            chunks.push(std::mem::take(&mut current));
        }
        current.push_str(&fragment);
    }
    if !current.is_empty() || chunks.is_empty() {
        chunks.push(current);
    }
    chunks
}

/// The badge letter and modifier class.
///
/// An unmerged file shows a red !. A whole file that was added shows a green
/// A, a deleted one a red D. A staged change shows a blue S and an unstaged
/// one a yellow M.
fn badge_for(entry: &Entry, section: Section) -> (&'static str, &'static str) {
    if entry.conflicted() {
        ("!", " badge-c")
    } else if entry.deleted() {
        ("D", " badge-d")
    } else if entry.added() {
        ("A", " badge-a")
    } else if section == Section::Staged {
        ("S", " badge-s")
    } else {
        ("M", "")
    }
}

fn render_tabs(input: &RenderInput<'_>) -> String {
    let s = input.strings;
    let mut out = String::new();
    out.push_str(&format!(
        r#"<div class="tab{active}" data-tab="summary">{summary}</div>"#,
        active = if input.active_tab == "summary" {
            " active"
        } else {
            ""
        },
        summary = esc(s.summary)
    ));
    for entry in input.entries {
        for section in [Section::Working, Section::Staged] {
            let belongs = match section {
                Section::Working => entry.working(),
                Section::Staged => entry.staged(),
            };
            if !belongs {
                continue;
            }
            let key = format!("{}:{}", section.key(), entry.path);
            let name = entry.path.rsplit(['/', '\\']).next().unwrap_or(&entry.path);
            let (mark, badge) = badge_for(entry, section);
            out.push_str(&format!(
                r#"<div class="tab{active}" data-tab="{key}"><span class="badge{badge}">{mark}</span>{name}</div>"#,
                active = if input.active_tab == key { " active" } else { "" },
                key = esc(&key),
                name = esc(name)
            ));
        }
    }
    out
}

fn entries_in<'a>(input: &RenderInput<'a>, section: Section) -> Vec<&'a Entry> {
    input
        .entries
        .iter()
        .filter(|entry| match section {
            Section::Working => entry.working(),
            Section::Staged => entry.staged(),
        })
        .collect()
}

fn is_expanded(input: &RenderInput<'_>, section: Section, path: &str) -> bool {
    input
        .expanded
        .iter()
        .any(|(sec, p)| *sec == section && p == path)
}

/// One file row. `show_triangle` is false on a file tab, where the file is
/// already open and there is nothing to expand.
fn render_file_row(
    input: &RenderInput<'_>,
    entry: &Entry,
    section: Section,
    expanded: bool,
    show_triangle: bool,
) -> String {
    let s = input.strings;
    let key = section.key();
    let path = esc(&entry.path);
    let conflict = entry.conflicted();
    let (mark, badge) = badge_for(entry, section);
    let badge_title = if conflict {
        format!(r#" title="{}""#, esc(s.conflict))
    } else {
        String::new()
    };
    let mut out = format!(
        r#"<div class="row{active}{conflict}">"#,
        active = if expanded { " expanded" } else { "" },
        conflict = if conflict { " conflict" } else { "" }
    );
    if show_triangle {
        out.push_str(&format!(
            r#"<button class="disclose" data-act="expand" data-sec="{key}" data-path="{path}">{arrow}</button>"#,
            arrow = if expanded { "▾" } else { "▸" }
        ));
    }
    out.push_str(&format!(
        r#"<span class="badge{badge}"{badge_title}>{mark}</span><span class="path" data-select="1" data-sec="{key}" data-path="{path}" title="{path}">{path}</span>"#,
        badge_title = badge_title
    ));
    if let Some(old) = &entry.old_path {
        out.push_str(&format!(r#"<span class="old">{} →</span>"#, esc(old)));
    }
    if conflict && section == Section::Working {
        out.push_str(&format!(
            r#"<button data-act="resolve-ours" data-path="{path}" title="{title}">{}</button>"#,
            esc(s.use_local),
            title = esc(s.use_local)
        ));
        out.push_str(&format!(
            r#"<button class="accept" data-act="resolve-theirs" data-path="{path}" title="{title}">{}</button>"#,
            esc(s.accept_remote),
            title = esc(s.accept_remote)
        ));
    } else {
        match section {
            Section::Working => {
                out.push_str(&format!(
                    r#"<button data-act="discard" data-path="{path}">{}</button>"#,
                    esc(s.discard)
                ));
                out.push_str(&format!(
                    r#"<button data-act="stage" data-path="{path}">{}</button>"#,
                    esc(s.stage)
                ));
            }
            Section::Staged => {
                out.push_str(&format!(
                    r#"<button data-act="unstage" data-path="{path}">{}</button>"#,
                    esc(s.unstage)
                ));
            }
        }
    }
    out.push_str("</div>");
    out
}

/// The header and the files of one group.
fn render_group(input: &RenderInput<'_>, section: Section) -> Group {
    let s = input.strings;
    let items = entries_in(input, section);
    let key = section.key();
    let title = if section == Section::Working {
        s.working_directory
    } else {
        s.staged_files
    };
    // The group triangle expands / collapses every file's inline diff.
    let all_expanded = !items.is_empty()
        && items
            .iter()
            .all(|entry| is_expanded(input, section, &entry.path));

    let mut head = String::from(r#"<div class="grp-head">"#);
    head.push_str(&format!(
        r#"<button class="disclose" data-act="toggle-all" data-sec="{key}" data-group-tri="{key}" title="{hint}">{arrow}</button><span class="grp-title">{title}</span><span class="count">{count}</span><span class="spacer"></span>"#,
        hint = esc(s.toggle_all),
        arrow = if all_expanded { "▾" } else { "▸" },
        title = esc(title),
        count = items.len()
    ));
    match section {
        Section::Working => {
            head.push_str(&format!(
                r#"<button data-act="discard-all">{}</button>"#,
                esc(s.discard_all)
            ));
            head.push_str(&format!(
                r#"<button data-act="stage-all">{}</button>"#,
                esc(s.stage_all)
            ));
        }
        Section::Staged => {
            head.push_str(&format!(
                r#"<button data-act="unstage-all">{}</button>"#,
                esc(s.unstage_all)
            ));
        }
    }
    head.push_str("</div>");

    let files = items
        .iter()
        .map(|entry| {
            let expanded = is_expanded(input, section, &entry.path);
            FileRow {
                path: entry.path.clone(),
                row: render_file_row(input, entry, section, expanded, true),
                open: expanded,
            }
        })
        .collect();
    Group {
        section,
        head,
        files,
    }
}

/// The row of the file a tab shows.
pub fn render_tab_row(input: &RenderInput<'_>, section: Section, path: &str) -> Option<TabFile> {
    let entry = input.entries.iter().find(|e| e.path == path)?;
    Some(TabFile {
        section,
        path: path.to_owned(),
        row: render_file_row(input, entry, section, true, false),
    })
}

fn render_menu(input: &RenderInput<'_>) -> String {
    let s = input.strings;
    let check = |on: bool| if on { "✓" } else { "" };
    format!(
        concat!(
            r#"<div class="mi" data-menu="open-in-editor">{open}<span>Ctrl+Enter</span></div>"#,
            r#"<div class="mi" data-menu="copy">{copy}<span>Ctrl+C</span></div>"#,
            r#"<div class="mi" data-menu="select-all">{all}<span>Ctrl+A</span></div>"#,
            r#"<div class="sep"></div>"#,
            r#"<div class="mi" data-menu="hide-whitespace">{ws}<span>{ws_check}</span></div>"#,
            r#"<div class="mi" data-menu="word-wrap">{wrap}<span>{wrap_check}</span></div>"#,
        ),
        open = esc(s.open_in_editor),
        copy = esc(s.copy),
        all = esc(s.select_all),
        ws = esc(s.hide_whitespace),
        ws_check = check(input.hide_whitespace),
        wrap = esc(s.word_wrap),
        wrap_check = check(input.word_wrap)
    )
}

/// One group of the summary list: the working directory or the staged files.
pub struct Group {
    pub section: Section,
    /// The header of the group: title, count and the buttons.
    pub head: String,
    /// The files of the group.
    pub files: Vec<FileRow>,
}

/// One file of a group.
pub struct FileRow {
    pub path: String,
    /// The row with the badge, the path and the buttons.
    pub row: String,
    /// Whether the inline diff of the file is expanded.
    pub open: bool,
}

/// The file a tab shows.
pub struct TabFile {
    pub section: Section,
    pub path: String,
    /// The row with the badge, the path and the buttons.
    pub row: String,
}

/// The parts of the view that change when the repository changes. They are
/// sent to the page as a message, so the frame is never reloaded.
pub struct Regions {
    /// The branch name.
    pub branch: String,
    /// The list of local branches.
    pub branch_menu: String,
    /// The options of the pull branch selector.
    pub pull_menu: String,
    /// The options of the push branch selector.
    pub push_menu: String,
    /// Whether Push has no safe default and must wait for an explicit choice.
    pub push_disabled: bool,
    /// The items of the context menu.
    pub ctx: String,
    pub tabs: String,
    /// The commit button.
    pub commit: String,
    /// The error box under the commit message.
    pub status: String,
    /// The groups with their files.
    pub groups: Vec<Group>,
    /// The file a tab shows, when a tab is open.
    pub tab: Option<TabFile>,
    /// The log of the git commands that ran.
    pub cmdlog: String,
    /// The author shown above the commit message.
    pub author: String,
}

/// Render the parts of the view the plugin updates.
pub fn render_regions(input: &RenderInput<'_>) -> Regions {
    let s = input.strings;
    let staged = input.entries.iter().filter(|e| e.staged()).count();
    let noun = if staged == 1 { s.file } else { s.files };
    let push_default = default_push_branch(input);
    let push_choice = input
        .push_selection
        .filter(|value| {
            input
                .remote_branches
                .iter()
                .any(|branch| branch.as_str() == *value)
        })
        .or(push_default);
    Regions {
        branch: esc(input.branch),
        branch_menu: render_branch_menu(input),
        pull_menu: render_remote_menu(input, default_pull_branch(input), input.pull_selection),
        push_menu: render_remote_menu(input, push_default, input.push_selection),
        push_disabled: push_choice.is_none(),
        ctx: render_menu(input),
        tabs: render_tabs(input),
        commit: format!(
            r#"<button class="primary" data-act="commit"{disabled}>{commit} {count} {noun}</button>"#,
            disabled = if staged == 0 { " disabled" } else { "" },
            commit = esc(s.commit),
            count = staged,
            noun = esc(noun)
        ),
        status: render_status(input),
        groups: vec![
            render_group(input, Section::Working),
            render_group(input, Section::Staged),
        ],
        tab: input
            .active_file
            .as_ref()
            .and_then(|(section, path)| render_tab_row(input, *section, path)),
        cmdlog: render_cmdlog(input),
        author: format!(
            r#"<span title="{author}">{name}</span>"#,
            author = esc(s.author),
            name = esc(input.author)
        ),
    }
}

/// The local branches of the repository.
fn render_branch_menu(input: &RenderInput<'_>) -> String {
    let mut out = String::new();
    for branch in input.branches {
        out.push_str(&format!(
            r#"<button class="{class}" data-act="switch-branch" data-value="{value}">{}</button>"#,
            esc(branch),
            class = if branch == input.branch { "cur" } else { "" },
            value = esc(branch)
        ));
    }
    out
}

/// The remote branch with the same name as the local branch. This is the
/// default for push: the current `HEAD` goes to the matching remote branch.
fn same_name_remote<'a>(input: &RenderInput<'a>) -> Option<&'a str> {
    input.remote_branches.iter().find_map(|spec| {
        let (_, name) = spec.split_once('/')?;
        (name == input.branch).then_some(spec.as_str())
    })
}

/// The default for pull: the configured upstream when it is one of the remote
/// branches, otherwise the same-name branch, otherwise the first one.
fn default_pull_branch<'a>(input: &RenderInput<'a>) -> Option<&'a str> {
    let upstream = input.upstream.filter(|spec| {
        input
            .remote_branches
            .iter()
            .any(|branch| branch.as_str() == *spec)
    });
    upstream
        .or_else(|| same_name_remote(input))
        .or_else(|| input.remote_branches.first().map(String::as_str))
}

/// The default for push: only the remote branch named after the local branch.
/// There is deliberately no fallback: pushing a feature branch to an unrelated
/// remote branch such as `main` must require an explicit choice.
fn default_push_branch<'a>(input: &RenderInput<'a>) -> Option<&'a str> {
    same_name_remote(input)
}

/// The options of a pull or push branch selector.
fn render_remote_menu(
    input: &RenderInput<'_>,
    default: Option<&str>,
    saved: Option<&str>,
) -> String {
    // A stored choice wins only while the branch still exists. A deleted
    // remote branch falls back to the upstream / same-name default.
    let chosen = saved
        .filter(|value| {
            input
                .remote_branches
                .iter()
                .any(|branch| branch.as_str() == *value)
        })
        .or(default);
    let mut out = String::new();
    if input.remote_branches.is_empty() {
        out.push_str(&format!(
            r#"<option value="" selected disabled>{}</option>"#,
            esc(input.strings.no_remote_branches)
        ));
    } else {
        if chosen.is_none() {
            out.push_str(&format!(
                r#"<option value="" selected disabled>{}</option>"#,
                esc(input.strings.choose_remote_branch)
            ));
        }
        for branch in input.remote_branches {
            let selected = if Some(branch.as_str()) == chosen {
                " selected"
            } else {
                ""
            };
            let value = esc(branch);
            out.push_str(&format!(
                r#"<option value="{value}"{selected}>{value}</option>"#
            ));
        }
    }
    out
}

/// The worktrees inside the project folder. Each item is
/// `(relative path, absolute path)`: the relative path identifies the
/// repository in the menu and is shown in full, the absolute one is a tooltip.
pub fn render_repo_menu(repos: &[(String, String)], current: &str) -> String {
    let mut out = String::new();
    for (relative, absolute) in repos {
        out.push_str(&format!(
            r#"<button class="{class}" data-act="switch-repo" data-value="{value}" title="{title}">{label}</button>"#,
            class = if relative == current { "cur" } else { "" },
            value = esc(relative),
            title = esc(absolute),
            label = esc(relative),
        ));
    }
    out
}

/// The error box under the commit message. The last git command is shown in
/// the command log, so it is not repeated here.
fn render_status(input: &RenderInput<'_>) -> String {
    match input.error {
        Some(error) => format!(r#"<div class="error">{}</div>"#, esc(error)),
        None => String::new(),
    }
}

/// The log of the git commands that ran.
fn render_cmdlog(input: &RenderInput<'_>) -> String {
    if input.commands.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    out.push_str(&esc(input.strings.git_commands));
    for command in input.commands {
        out.push_str(&format!("<code>{}</code>", esc(command)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::parse_patch;
    use crate::i18n::strings;

    fn input<'a>(
        strings: &'a Strings,
        entries: &'a [Entry],
        branches: &'a [String],
        commands: &'a [String],
    ) -> RenderInput<'a> {
        RenderInput {
            strings,
            branch: "master",
            branches,
            remote_branches: &[],
            upstream: None,
            pull_selection: None,
            push_selection: None,
            author: "fanjx <f@example.com>",
            entries,
            active_tab: "summary",
            active_file: None,
            expanded: &[],
            hide_whitespace: false,
            word_wrap: false,
            commands,
            error: None,
        }
    }

    /// The rows of a group, as one markup.
    fn rows(regions: &Regions, section: Section) -> String {
        regions
            .groups
            .iter()
            .find(|group| group.section == section)
            .map(|group| {
                group
                    .files
                    .iter()
                    .map(|file| file.row.clone())
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default()
    }

    #[test]
    fn renders_branch_controls_badges_and_command_log() {
        let s = strings("en");
        let entries = vec![
            Entry {
                path: "README.md".into(),
                old_path: None,
                index: ' ',
                worktree: 'M',
            },
            Entry {
                path: "lib.rs".into(),
                old_path: None,
                index: 'M',
                worktree: ' ',
            },
        ];
        let branches = vec!["main".to_owned(), "master".to_owned()];
        let commands = vec!["git status --porcelain=v1 -z --untracked-files=all".to_owned()];
        let regions = render_regions(&input(s, &entries, &branches, &commands));
        assert_eq!(regions.branch, "master");
        assert!(regions.branch_menu.contains("data-act=\"switch-branch\""));
        assert!(regions.tabs.contains(">M<"));
        assert!(regions.tabs.contains(">S<"));
        assert!(regions.commit.contains("Commit 1 file"));
        assert!(regions.cmdlog.contains("git status --porcelain=v1"));
        assert!(rows(&regions, Section::Working).contains("data-act=\"expand\""));
        assert!(regions.ctx.contains("data-menu=\"hide-whitespace\""));
        assert!(
            !rows(&regions, Section::Working).contains("diff --git"),
            "no diff --git header in the view"
        );
        let document = shell(s, "/project");
        assert!(document.contains("data-branches"));
        assert!(document.contains("id=\"branch-menu\""));
        assert!(document.contains("data-act=\"pull\""));
        assert!(document.contains("data-act=\"push\""));
        assert!(document.contains("data-act=\"ai-commit\""));
        assert!(document.contains("AI Commit"));
        let ai = document.find("data-act=\"ai-commit\"").unwrap();
        let commit = document.find("id=\"commit-row\"").unwrap();
        assert!(ai < commit, "the AI button sits left of the commit button");
        assert!(
            !document.contains("data-act=\"refresh\""),
            "the toolbar keeps the only refresh button"
        );
        let branch = document
            .find("id=\"branch-menu\"")
            .expect("the branch selector is in the header");
        let pull = document
            .find("id=\"pull-branch\"")
            .expect("the pull selector is in the header");
        let push = document
            .find("id=\"push-branch\"")
            .expect("the push selector is in the header");
        assert!(
            branch < pull && pull < push,
            "both selectors sit on the header line"
        );
    }

    #[test]
    fn the_document_holds_no_state_so_the_frame_is_never_reloaded() {
        let s = strings("en");
        let document = shell(s, "/project");
        assert_eq!(document, shell(s, "/project"));
        assert!(!document.contains("a.rs"), "the document names no file");
        assert!(!document.contains("master"), "the document names no branch");
        assert!(
            document.contains("id=\"content\""),
            "the changing parts are regions"
        );
        assert!(
            document.contains("data-project=\"/project\""),
            "the document names the project the page shows"
        );
    }

    #[test]
    fn every_region_the_page_updates_exists_in_the_document() {
        let document = shell(strings("en"), "/project");
        for id in [
            "branch-label",
            "branch-menu",
            "pull-branch",
            "push-branch",
            "ctx",
            "tabs",
            "commit-row",
            "msg-status",
            "content",
            "cmdlog",
            "composer-author",
            "msg",
        ] {
            assert!(
                document.contains(&format!("id=\"{id}\"")),
                "the document has no region {id}"
            );
        }
    }

    #[test]
    fn remote_menus_use_upstream_for_pull_and_same_name_for_push() {
        let s = strings("en");
        let entries: Vec<Entry> = Vec::new();
        let branches: Vec<String> = Vec::new();
        let commands: Vec<String> = Vec::new();
        let remotes = vec![
            "origin/main".to_owned(),
            "origin/master".to_owned(),
            "upstream/master".to_owned(),
        ];
        let mut data = input(s, &entries, &branches, &commands);
        data.remote_branches = &remotes;
        data.upstream = Some("upstream/master");

        let regions = render_regions(&data);
        assert!(
            regions
                .pull_menu
                .contains("<option value=\"upstream/master\" selected>upstream/master</option>")
        );
        assert!(
            regions
                .push_menu
                .contains("<option value=\"origin/master\" selected>origin/master</option>"),
            "push defaults to the remote branch named after the local branch"
        );
        assert!(!regions.push_disabled);

        data.upstream = None;
        let regions = render_regions(&data);
        assert!(
            regions
                .pull_menu
                .contains("<option value=\"origin/master\" selected>origin/master</option>")
        );
        assert!(
            regions
                .push_menu
                .contains("<option value=\"origin/master\" selected>origin/master</option>")
        );

        let empty = render_regions(&input(s, &entries, &branches, &commands));
        assert!(empty.pull_menu.contains("No remote branches"));
        assert!(empty.push_menu.contains("No remote branches"));
        assert!(empty.push_disabled);
    }

    #[test]
    fn saved_remote_branch_choices_win_and_stale_choices_fall_back() {
        let s = strings("en");
        let entries: Vec<Entry> = Vec::new();
        let branches: Vec<String> = Vec::new();
        let commands: Vec<String> = Vec::new();
        let remotes = vec![
            "origin/main".to_owned(),
            "origin/master".to_owned(),
            "upstream/master".to_owned(),
        ];
        let mut data = input(s, &entries, &branches, &commands);
        data.remote_branches = &remotes;
        data.upstream = Some("upstream/master");
        data.pull_selection = Some("origin/main");
        data.push_selection = Some("upstream/master");

        let regions = render_regions(&data);
        assert!(
            regions
                .pull_menu
                .contains("<option value=\"origin/main\" selected>origin/main</option>")
        );
        assert!(
            regions
                .push_menu
                .contains("<option value=\"upstream/master\" selected>upstream/master</option>")
        );

        data.pull_selection = Some("origin/deleted");
        data.push_selection = Some("origin/deleted");
        let regions = render_regions(&data);
        assert!(
            regions
                .pull_menu
                .contains("<option value=\"upstream/master\" selected>upstream/master</option>"),
            "a stale pull choice falls back to upstream"
        );
        assert!(
            regions
                .push_menu
                .contains("<option value=\"origin/master\" selected>origin/master</option>"),
            "a stale push choice falls back to the same-name branch"
        );
        assert!(!regions.push_disabled);
    }

    #[test]
    fn push_stays_disabled_without_a_matching_remote_branch() {
        let s = strings("en");
        let entries: Vec<Entry> = Vec::new();
        let branches: Vec<String> = Vec::new();
        let commands: Vec<String> = Vec::new();
        let remotes = vec!["origin/main".to_owned()];
        let mut data = input(s, &entries, &branches, &commands);
        data.branch = "feature/new";
        data.remote_branches = &remotes;
        data.upstream = Some("origin/main");

        let regions = render_regions(&data);
        assert!(regions.push_menu.contains(
            "<option value=\"\" selected disabled>Choose a remote branch first</option>"
        ));
        assert!(
            !regions.push_menu.contains("value=\"origin/main\" selected"),
            "an unrelated remote branch must not become the push default"
        );
        assert!(regions.push_disabled);

        data.push_selection = Some("origin/main");
        let regions = render_regions(&data);
        assert!(
            regions
                .push_menu
                .contains("<option value=\"origin/main\" selected>origin/main</option>")
        );
        assert!(!regions.push_disabled, "an explicit choice enables Push");
    }

    #[test]
    fn errors_are_shown_but_the_last_command_is_not_repeated() {
        let s = strings("en");
        let commands = vec!["git add -- a.rs".to_owned()];
        let mut data = input(s, &[], &[], &commands);
        data.error = Some("boom");
        let regions = render_regions(&data);
        assert!(regions.status.contains("boom"));
        assert!(
            !regions.status.contains("git add"),
            "the command belongs to the command log, not to the status box"
        );
    }

    #[test]
    fn badges_use_the_colour_of_the_change() {
        let s = strings("en");
        let entries = vec![
            Entry {
                path: "new.rs".into(),
                old_path: None,
                index: '?',
                worktree: '?',
            },
            Entry {
                path: "added.rs".into(),
                old_path: None,
                index: 'A',
                worktree: ' ',
            },
            Entry {
                path: "staged.rs".into(),
                old_path: None,
                index: 'M',
                worktree: ' ',
            },
            Entry {
                path: "dirty.rs".into(),
                old_path: None,
                index: ' ',
                worktree: 'M',
            },
        ];
        let branches: Vec<String> = vec![];
        let commands: Vec<String> = vec![];
        let regions = render_regions(&input(s, &entries, &branches, &commands));
        let group = |section| {
            regions
                .groups
                .iter()
                .find(|group| group.section == section)
                .expect("the group")
        };
        let row = |section, path: &str| {
            group(section)
                .files
                .iter()
                .find(|file| file.path == path)
                .expect("the file")
                .row
                .clone()
        };
        assert!(
            row(Section::Working, "new.rs").contains("badge-a\">A<"),
            "an untracked file is a green A"
        );
        assert!(
            row(Section::Working, "dirty.rs").contains("class=\"badge\">M<"),
            "an unstaged change is a yellow M"
        );
        assert!(
            row(Section::Staged, "added.rs").contains("badge-a\">A<"),
            "a staged addition is a green A"
        );
        assert!(
            row(Section::Staged, "staged.rs").contains("badge-s\">S<"),
            "a staged change is a blue S"
        );
    }

    #[test]
    fn conflicts_stay_in_working_directory_with_resolution_actions() {
        let entries = vec![Entry {
            path: "a.rs".into(),
            old_path: None,
            index: 'U',
            worktree: 'U',
        }];
        let regions = render_regions(&input(strings("en"), &entries, &[], &[]));
        let working = rows(&regions, Section::Working);
        let staged = rows(&regions, Section::Staged);
        assert!(working.contains(r#"class="row conflict""#));
        assert!(working.contains("badge-c\" title=\"Conflict\">!"));
        assert!(working.contains(r#"data-act="resolve-ours" data-path="a.rs""#));
        assert!(working.contains(r#"data-act="resolve-theirs" data-path="a.rs""#));
        assert!(working.contains(">Use local<"));
        assert!(working.contains(">Accept remote<"));
        assert!(!working.contains(r#"data-act="discard" data-path="a.rs""#));
        assert!(!working.contains(r#"data-act="stage" data-path="a.rs""#));
        assert!(staged.is_empty(), "unmerged files are not staged changes");

        let zh = rows(
            &render_regions(&input(strings("zh-CN"), &entries, &[], &[])),
            Section::Working,
        );
        assert!(zh.contains(">使用本地<"));
        assert!(zh.contains(">接收远端<"));
    }

    #[test]
    fn inline_diff_has_hunk_controls_and_collapsed_context() {
        let s = strings("zh-CN");
        let patch = parse_patch(concat!(
            "diff --git a/a.rs b/a.rs\n",
            "--- a/a.rs\n",
            "+++ b/a.rs\n",
            "@@ -1,7 +1,7 @@\n",
            " c1\n",
            " c2\n",
            " c3\n",
            " c4\n",
            " c5\n",
            "-old\n",
            "+new\n",
        ));
        let file = FileDiff {
            section: Section::Working,
            path: "a.rs",
            file: patch.first(),
        };
        let options = DiffOptions {
            strings: s,
            word_wrap: false,
        };
        let html = render_inline_fragments(&options, &file).concat();
        assert!(html.contains("data-act=\"stage-hunk\""));
        assert!(html.contains("data-act=\"discard-hunk\""));
        assert!(html.contains("data-act=\"stage-lines\""));
        assert!(html.contains("data-expand-ctx"));
        assert!(html.contains("行未更改"));
        assert!(html.contains("暂存此块"));
        assert!(html.contains("class=\"dl add\""));
        assert!(!html.contains("@@ -1,7"), "hunk header is not displayed");
    }

    #[test]
    fn a_file_tab_shows_only_that_file_not_the_summary_lists() {
        let s = strings("en");
        let entries = vec![
            Entry {
                path: "a.rs".into(),
                old_path: None,
                index: ' ',
                worktree: 'M',
            },
            Entry {
                path: "b.rs".into(),
                old_path: None,
                index: 'M',
                worktree: ' ',
            },
        ];
        let branches: Vec<String> = vec![];
        let commands: Vec<String> = vec![];
        let mut data = input(s, &entries, &branches, &commands);
        data.active_tab = "wd:a.rs";
        data.active_file = Some((Section::Working, "a.rs".into()));
        let regions = render_regions(&data);
        let tab = regions.tab.expect("the tab shows a file");
        assert_eq!(tab.path, "a.rs");
        assert!(
            !tab.row.contains("data-act=\"toggle-all\""),
            "no group triangle"
        );
        assert!(
            !tab.row.contains("data-file-path=\"b.rs\""),
            "only the active file has a row"
        );
    }

    #[test]
    fn deleted_files_show_a_red_d_badge() {
        let s = strings("en");
        let entries = vec![Entry {
            path: "gone.rs".into(),
            old_path: None,
            index: ' ',
            worktree: 'D',
        }];
        let branches: Vec<String> = vec![];
        let commands: Vec<String> = vec![];
        let regions = render_regions(&input(s, &entries, &branches, &commands));
        assert!(regions.tabs.contains("badge-d\">D<"));
        let working = regions
            .groups
            .iter()
            .find(|group| group.section == Section::Working)
            .expect("the working group");
        assert!(working.head.contains("data-act=\"toggle-all\""));
        assert!(working.files[0].row.contains("badge-d\">D<"));
    }

    #[test]
    fn chunks_keep_the_markup_and_fit_the_limit() {
        let fragments = vec![
            "<div>a</div>".to_owned(),
            "<div>b</div>".to_owned(),
            "<div>c</div>".to_owned(),
        ];
        let chunks = pack_chunks(fragments.clone(), 20);
        assert!(chunks.len() > 1, "the markup is split");
        for chunk in &chunks {
            assert!(chunk.len() <= 20, "a chunk fits the limit");
        }
        assert_eq!(
            chunks.concat(),
            fragments.concat(),
            "the markup is the same"
        );
    }

    #[test]
    fn one_element_that_is_too_big_stays_whole() {
        let fragments = vec!["x".repeat(50)];
        let chunks = pack_chunks(fragments.clone(), 10);
        assert_eq!(chunks, fragments, "an element is never cut in half");
    }
}
