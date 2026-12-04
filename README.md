# 插件名：Merge

# 需求目标（草稿）
![草稿1](image.png)

![草稿2](image-1.png)

![右键菜单](image-2.png)

Precise and Flexible
Commit exactly what you want with line-by-line and hunk staging. Select one or more lines to split hunks into multiple changes.

Sublime Highlighting
With the power of Sublime Text syntax highlighting, you can understand exactly what's been changed in a commit. With over 40 supported languages out of the box, and automatic loading of installed third-party syntaxes, we've got you covered.

Real Git
When you're using Sublime Merge, you're using Git. View the exact Git commands you're using, and seamlessly transition between the command line and Sublime Merge.

默认折叠未更改内容

支持中英文

# 细节问题
1.在 summary 中 的 工作区和暂存区 对应的文件，左边有三角，点开三角向下展开，不是跳到对应的tab
2.工作区文件和对应的tab前面有 M 标识，暂存后，暂存区和对应的tab 前面有 S 标识
3.commit 完成后，对应的文字输入框清空
4.tab栏上面 ⑂ 处按钮改成可切换本地分支；右边有两组按钮，一组是pull，另一组是push
5.diff --git 命令不用显示展示
6.优化界面闪烁
7.侧边栏标识修改成更贴切的



# 代码规范：
https://google.github.io/styleguide/rustguide.html










# Git Sentinel

A custom Git side bar for OpenIDEA. It mirrors the Commit tool window: a branch
header, a commit message box, a **Working Directory** section and a **Staged
Files** section. Selecting a file shows its diff with added/removed lines
highlighted. Buttons stage, unstage and discard changes and create the commit.

The view is declared in `plugin.toml` and rendered by the plugin as a themed
HTML body (`Body::Html`), so it follows the IDE light/dark theme. It talks to
the plugin over `openidea.postMessage`.

## Data sources

- `git status --porcelain=v1 -z --untracked-files=all` — the working-tree and
  index state, split into unstaged / staged files (including renames).
- `git diff -- <path>` and `git diff --cached -- <path>` — the selected file's
  unstaged and staged patches.
- `host::pending_commit()` (`vcs.read`) — the commit draft the IDE is currently
  preparing. Its message is used to prefill the message box, and its included
  changes are shown as the "Included in Commit" count in the status line.

## Capabilities and why they are needed

| Capability | Risk | Why |
| --- | --- | --- |
| `project.read` | Low | Read the project root and run git in it. |
| `vcs.read` | Low | Read the IDE's pending commit draft (`host::pending_commit`). |
| `events` | Low | Refresh the side bar when `vcs-changed` fires. |
| `process:git` | **High** | **Required** to run `git status`, `git diff`, `git rev-parse`, `git add`, `git restore`, `git reset`, `git commit` and `git log` in the project root. The plugin asks for the program name `git`; OpenIDEA resolves it on your `PATH` at consent time and pins the executable. Without this capability the view can only show the IDE's pending commit draft and all action buttons are disabled. |

No network access, credentials, or files outside the project are used.

The `process:git` capability is intentionally high risk: this plugin changes
your index and working tree when you press Stage / Unstage / Discard / Commit.
Review the diff before pressing those buttons; Discard cannot be undone by the
plugin.

## Build, test and run locally

```sh
cargo test
openidea-plugin check
openidea-plugin build
openidea-plugin link
```

Then enable the plugin in **Settings › Plugins** (grant the listed
capabilities) and open **Git Sentinel** in the right tool-window area, or run
**Git Sentinel: Open Side Bar** from Find Action. Use
**Git Sentinel: Refresh** after external git operations.

`cargo test` uses the SDK's mock host; no IDE and no real git repository are
needed. `openidea-plugin build` compiles the component to
`dist/plugin.wasm` and validates it with `openidea-plugin check`.
