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
1.点击按钮会卡顿，会有页面闪烁
2.会有报错 invalid:mesages are limited to 8388608 bytes




# 代码规范：
https://google.github.io/styleguide/rustguide.html

# 实现说明

## 对照需求

| 需求 | 实现 |
| --- | --- |
| 独立侧边栏 | `plugin.toml` 声明 `[[contributes.views]] id = "merge"`，`on-view:merge` 激活，`Views::render` 返回主题化 `Body::Html` |
| 1. 三角向下展开、不跳 tab | 每行左侧 `data-act="expand"` 只切换 `State::expanded`，diff 通过 `post_view_message` 增量插入当前行下方；`active_tab` 不变。点击文件名才切到对应 tab |
| 2. 工作区 M / 暂存区 S | `Section::badge()` 给行和 tab 统一前缀 `M` / `S`，暂存后同一文件在暂存区显示 `S` |
| 3. commit 后清空输入框 | `commit` 成功后 `State::message.clear()` 并刷新 |
| 4. ⑂ 切换分支、pull / push | `⑂ <branch> ▾` 展开本地分支列表（`git for-each-ref`），选择后 `git switch`；右侧两组按钮执行 `git pull` / `git push` |
| 5. 不显示 `diff --git` | diff 只渲染 hunk 内容，不显示 `diff --git` / `index` / `---` / `+++` / `@@` 头；hunk 条只有两个行号 |
| 6. 优化界面闪烁 | 视图文档是**常量**：`ui::shell()` 只返回一份不含任何状态、文件名、分支名的 HTML，插件与页面都无法让它变化，因此 frame 永不重建。分支菜单、分组三角、行选中、上下文折叠、自动换行全部在页面内处理；插件侧通过 `post_view_message` 增量下发 `state` / `summary` / `files` / `tab` / `inline` / `chunk`；页面加载后回送 `ready`，插件按 0 / 250 / 1000 ms 重试补发初始状态；仅 git 状态计数真正变化时才 `refresh_view`，此时文档不变故不会闪烁 |
| 7. 更贴切的侧边栏标识 | `icon.svg`：两条分支汇合为一个提交的图形，插件与视图均使用它 |
| 1. 点击按钮卡顿、闪烁 | 点击**不再重建页面**：`ui::render_regions` 拆成 summary / 分组头 / 文件行 / diff 四类片段，插件按 `Sent` 记录页面已有内容，只下发**变化**的部分，页面用 `applySummary` / `applyFiles` / `setRow` / `applyInline` 局部改 DOM（滚动位置、选中行、输入焦点都不丢）。同时插件缓存 `git diff` 结果（`State::diffs`），仓库没变就不重跑 diff，也不重复发同一份 markup |
| 2. `messages are limited to 8388608 bytes` | IDE 的单条消息上限是 8 MiB（`MAX_VIEW_MESSAGE = 8 << 20`）。插件把内容拆成小片段：diff 按元素切成 `chunk`（每条 ≤ 1 MiB），文件行按 `files` 消息分片（`part` / `last`），页面顺序拼接后得到与整体一致的 DOM；同时删掉只写不读的 `data-content` 属性，行体积减半 |
| 文件 tab 只展示文件内容 | `active_file` 存在时内容区只显示该文件：一行文件行 + 该文件的 diff（`tab` 消息 + `inline`/`chunk` 消息），不渲染 Summary、Working Directory、Staged Files 列表；tab 栏仍保留 |
| 分组三角 = 展开/收起本区所有 diff | `toggle-all` 一次把该区所有文件加入/移出 `expanded`，随后统一走 `push_state`：分组头变化就重发该分组，展开的文件各自下发 diff；文件列表始终可见 |
| 整文件删除显示红色 D | `Entry::deleted()` → `badge_for` 返回 `D` + `badge-d`（`--openidea-danger`），行与 tab 一致 |
| 暂存/提交/拉取/推送等展示命令 | `Git::commands` 记录每一次 `git` 调用，`record_commands` 不再过滤任何命令；首屏记录读取命令，之后动作命令追加且不会被刷新冲掉，日志上限 16 条 |
| Precise and Flexible | 每个 hunk 提供 Stage Hunk / Discard Hunk / Unstage Hunk；选中一行或多行后 Stage Selected Lines 用 `git apply --cached` 拆分暂存（`build_partial_patch` 与 `git add -p` 同样的变换） |
| Sublime Highlighting | `highlight.rs` 基于扩展名的轻量词法着色（关键字、字符串、注释、数字、函数、类型），覆盖常见语言；非完整 Sublime 语法引擎 |
| Real Git | 所有操作走 `git` 进程，视图底部显示最近执行的精确命令文本 |
| 补丁保真（EOF / CRLF） | `parse_patch` 保留每行原始字节：CRLF 的 `CR` 属于内容并原样保留；`\ No newline at end of file` 变成所跟随行的 `no_newline` 标记。`build_partial_patch` 按 git 的写法重新输出该标记并在必要时把「无换行的删除」拆成「删除 + 新增」，因此暂存结果与工作区字节完全一致，不会多加一个换行 |
| hunk 内的 `+++` / `---` | 文件头只在第一个 `@@` 之前识别；进入 hunk 后 `+++counter;`、`---` 一律按内容处理（增行 / 删行），不会被误判成文件头而丢失 |
| 默认折叠未更改内容 | 连续超过 3 行的上下文折叠为「⋯ N unchanged lines」，点击展开 |
| 支持中英文 | `host::locale()` 选择 `i18n::strings`；清单标题由 `locales/zh-CN.json` 翻译 |
| 右键菜单 | Open in Editor / Copy / Select All / Hide Whitespace Changes / Word Wrap，含 Ctrl+Enter、Ctrl+C、Ctrl+A |

## 代码结构

| 文件 | 职责 |
| --- | --- |
| `src/lib.rs` | `Plugin` / `Views` 实现、视图状态、动作分发、增量消息 |
| `src/git.rs` | `Git` 命令封装、porcelain 状态解析、`Patch`/`Hunk` 解析、部分暂存补丁生成、分支/pull/push |
| `src/ui.rs` | HTML/CSS/JS 渲染：折叠上下文、hunk 工具条、分支菜单、右键菜单、命令日志 |
| `src/protocol.rs` | 沙箱页面 `postMessage` 协议解析 |
| `src/i18n.rs` | 中英文 UI 文案 |
| `src/highlight.rs` | 轻量语法着色与 HTML 转义 |
| `locales/zh-CN.json` | 清单字符串中文翻译 |
| `icon.svg` | 侧边栏与插件图标 |

## 能力与风险

| 能力 | 风险 | 原因 |
| --- | --- | --- |
| `project.read` | 低 | 读取项目根目录、在根目录运行 git、打开编辑器位置 |
| `vcs.read` | 低 | `host::pending_commit()` 读取 IDE 正在准备的提交草稿 |
| `events` | 低 | `vcs-changed` 时刷新侧边栏 |
| `process:git` | **高** | 运行 `git status` / `diff` / `apply` / `add` / `restore` / `commit` / `switch` / `pull` / `push`。授权时 IDE 在 `PATH` 中解析 `git` 并固定可执行文件 |
| `clipboard` | 中（可选） | 右键菜单 Copy；拒绝后其它功能正常 |

`process:git` 会真实修改索引、工作树和分支，Discard Hunk / Discard All 不可由插件撤销，使用前请确认 diff。

## 构建与验证

```sh
cargo fmt
cargo test
openidea-plugin check
openidea-plugin build
openidea-plugin link
```

在 **设置 › 插件** 中允许权限后，打开右侧 **Merge** 工具窗口，或运行 **Merge: Open**。
`cargo test` 使用 SDK 的 MockHost，不需要 IDE 或真实仓库。

其中 `src/git.rs` 的一组测试会在 `target/merge-git-tests/` 下建临时仓库并调用**真实 git**，
直接比对索引里的字节，覆盖：末尾换行缺失（单侧 / 双侧）、CRLF 文件、只选中 hunk 的一部分、
以及看起来像文件头的行。运行这些测试需要本机有 `git`。

`src/lib.rs` 的一组测试用 MockHost 检查消息协议：超大 diff 会被切成多条消息（每条都小于 IDE 的
8 MiB 上限）、没变化的 diff 不会重复发送、没变化的仓库不会重复跑 `git diff`、折叠后重新展开的文件
会重新拿到 diff。

## 发布

发布由维护者手动执行，仓库里不自动发版：

```sh
cargo fmt --check
cargo test
openidea-plugin check
openidea-plugin build
openidea-plugin pack . --key .openidea/publisher.key --publisher jackhb1999 --out jackhb1999.merge-<版本>.oiplugin
openidea-plugin check jackhb1999.merge-<版本>.oiplugin
sha256sum jackhb1999.merge-<版本>.oiplugin
```

打包后把 `.oiplugin` 传到 GitHub Release，并把 SHA-256 写进 registry 的
`plugins/jackhb1999.merge.toml`。私钥 `.openidea/publisher.key` 不进仓库。

