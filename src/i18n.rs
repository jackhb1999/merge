//! UI strings for the view's HTML body.
//!
//! Manifest and view titles are translated by the IDE from `locales/*.json`.
//! Text assembled by the plugin (notifications, HTML) is translated here by
//! reading `host::locale()` when the view is rendered.

/// Every label the HTML body uses.
#[derive(Clone, Copy, Debug)]
pub struct Strings {
    pub summary: &'static str,
    pub working_directory: &'static str,
    pub staged_files: &'static str,
    pub commit_message: &'static str,
    pub commit: &'static str,
    pub discard_all: &'static str,
    pub stage_all: &'static str,
    pub unstage_all: &'static str,
    pub discard: &'static str,
    pub stage: &'static str,
    pub unstage: &'static str,
    pub discard_hunk: &'static str,
    pub stage_hunk: &'static str,
    pub unstage_hunk: &'static str,
    pub stage_selected: &'static str,
    pub included_in_commit: &'static str,
    pub unchanged_lines: &'static str,
    pub pull: &'static str,
    pub push: &'static str,
    pub pulling: &'static str,
    pub pushing: &'static str,
    pub task_starting: &'static str,
    pub task_done: &'static str,
    pub diff_too_large: &'static str,
    pub branches: &'static str,
    pub remote_branch: &'static str,
    pub no_remote_branches: &'static str,
    pub switch_repository: &'static str,
    pub unknown_repository: &'static str,
    pub no_changes: &'static str,
    pub open_in_editor: &'static str,
    pub copy: &'static str,
    pub select_all: &'static str,
    pub hide_whitespace: &'static str,
    pub word_wrap: &'static str,
    pub git_commands: &'static str,
    pub no_project: &'static str,
    pub git_unavailable: &'static str,
    pub select_lines_first: &'static str,
    pub refresh: &'static str,
    pub files: &'static str,
    pub file: &'static str,
    pub author: &'static str,
    pub toggle_all: &'static str,
    pub no_newline_at_eof: &'static str,
    pub loading: &'static str,
}

const EN: Strings = Strings {
    summary: "Summary",
    working_directory: "Working Directory",
    staged_files: "Staged Files",
    commit_message: "Commit Message",
    commit: "Commit",
    discard_all: "Discard All",
    stage_all: "Stage All",
    unstage_all: "Unstage All",
    discard: "Discard",
    stage: "Stage",
    unstage: "Unstage",
    discard_hunk: "Discard Hunk",
    stage_hunk: "Stage Hunk",
    unstage_hunk: "Unstage Hunk",
    stage_selected: "Stage Selected Lines",
    included_in_commit: "Included in Commit",
    unchanged_lines: "unchanged lines",
    pull: "Pull",
    push: "Push",
    pulling: "Pulling…",
    pushing: "Pushing…",
    task_starting: "Starting…",
    task_done: "Done",
    diff_too_large: "Diff is too large. Open the file in the editor.",
    branches: "Switch branch",
    remote_branch: "Remote branch",
    no_remote_branches: "No remote branches",
    switch_repository: "Switch repository",
    unknown_repository: "Choose one of the repositories in this folder.",
    no_changes: "No changes",
    open_in_editor: "Open in Editor...",
    copy: "Copy",
    select_all: "Select All",
    hide_whitespace: "Hide Whitespace Changes",
    word_wrap: "Word Wrap",
    git_commands: "Git commands",
    loading: "Working…",
    no_project: "Open a project to see its Git changes.",
    git_unavailable: "Merge cannot read this repository:",
    select_lines_first: "Select one or more changed lines first.",
    refresh: "Refresh",
    files: "files",
    file: "file",
    author: "Author",
    toggle_all: "Expand or collapse every file's diff in this section",
    no_newline_at_eof: "No newline at end of file",
};

const ZH: Strings = Strings {
    summary: "摘要",
    working_directory: "工作区",
    staged_files: "暂存区",
    commit_message: "提交信息",
    commit: "提交",
    discard_all: "全部丢弃",
    stage_all: "全部暂存",
    unstage_all: "全部取消暂存",
    discard: "丢弃",
    stage: "暂存",
    unstage: "取消暂存",
    discard_hunk: "丢弃此块",
    stage_hunk: "暂存此块",
    unstage_hunk: "取消暂存此块",
    stage_selected: "暂存选中行",
    included_in_commit: "已纳入提交",
    unchanged_lines: "行未更改",
    pull: "拉取",
    push: "推送",
    pulling: "拉取中…",
    pushing: "推送中…",
    task_starting: "开始…",
    task_done: "完成",
    diff_too_large: "diff 过大，请在编辑器中打开。",
    branches: "切换分支",
    remote_branch: "远程分支",
    no_remote_branches: "无远程分支",
    switch_repository: "切换仓库",
    unknown_repository: "请选择该文件夹下的仓库。",
    no_changes: "无更改",
    open_in_editor: "在编辑器中打开...",
    copy: "复制",
    select_all: "全选",
    hide_whitespace: "隐藏空白字符改动",
    word_wrap: "自动换行",
    git_commands: "Git 命令",
    loading: "执行中…",
    no_project: "请先打开一个项目以查看 Git 改动。",
    git_unavailable: "Merge 无法读取该仓库：",
    select_lines_first: "请先选中一行或多行改动。",
    refresh: "刷新",
    files: "个文件",
    file: "个文件",
    author: "作者",
    toggle_all: "展开或收起本区所有文件的 diff",
    no_newline_at_eof: "文件末尾没有换行",
};

/// Pick the strings for a BCP 47 UI tag. Any Chinese tag uses `ZH`.
pub fn strings(locale: &str) -> &'static Strings {
    if locale.starts_with("zh") { &ZH } else { &EN }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_tags_use_chinese_strings() {
        assert_eq!(strings("zh-CN").working_directory, "工作区");
        assert_eq!(strings("zh").stage_hunk, "暂存此块");
        assert_eq!(strings("en").stage_hunk, "Stage Hunk");
        assert_eq!(strings("fr").stage_hunk, "Stage Hunk");
    }
}
