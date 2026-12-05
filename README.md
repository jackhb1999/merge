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

# 细节问题（已实现）
1. 标识颜色：整文件删除显示红色 D，整文件新增显示绿色 A，暂存显示蓝色 S，工作区修改显示黄色 M
2. Html 内部做 diff 行窗口化：长 diff 只在视口附近保留真实行，视口外换成等高占位，滚动时换入换出；行选中与 hunk 操作跨窗口保留；最后一个 `chunk` 带 `last` 标记
3. git 操作展示 loading：动作消息带 `request`，插件在执行成功或失败后都回 `done`，页面收到 `done` 或 8 秒超时后关闭提示
4. 文件 tab 只展示当前文件：切换到另一个文件时强制替换内容区，不再把点过的多个文件叠加；同一文件行信息变化仍原地更新，避免闪烁
5. git 操作 loading：在内容区居中显示 Spinner 与文字，不加遮罩、不做卡片，也不拦截点击；`done` 或 8 秒超时后移除
6. 提交、推送、拉取后刷新：仓库动作成功后清空页面发送缓存，强制重新下发工作区与暂存区文件列表；已提交的文件不再留在暂存区
7. 去掉提交按钮旁的「行 1, 列 1」：同步移除 `cursor` 状态字段、页面节点与中英文文案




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
| 6. 优化界面闪烁 | 视图文档是**常量**：`ui::shell()` 只返回一份不含任何状态、文件名、分支名的 HTML，插件与页面都无法让它变化，因此 frame 永不重建。分支菜单、分组三角、行选中、上下文折叠、自动换行、tab 切换全部在页面内处理；插件侧通过 `post_view_message` 增量下发 `state` / `tab` / `inline` / `inline-all`；页面加载后回送 `ready`，插件按 0 / 250 / 1000 ms 重试补发初始状态；仅 git 状态计数真正变化时才 `refresh_view`，此时文档不变故不会闪烁 |
| 7. 更贴切的侧边栏标识 | `icon.svg`：两条分支汇合为一个提交的图形，插件与视图均使用它 |
| 文件 tab 只展示文件内容 | `active_file` 存在时只渲染该文件的行 + 全部 hunk（含折叠未更改块），不渲染 Summary、Working Directory、Staged Files 列表；tab 栏仍保留 |
| 分组三角 = 展开/收起本区所有 diff | `toggle-all` 一次把该区所有文件加入/移出 `expanded`，批量下发 `inline-all` 增量消息；文件列表始终可见 |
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
| 文件 tab 只显示当前文件 | `applyTab` 在切换文件时强制替换内容区，不再叠加之前点过的文件；同一文件仍走 `setRow` 原地更新 |
| 徽章颜色 | `Entry::added()` / `badge_for()` 按 D 红、A 绿、S 蓝、M 黄着色，行与 tab 一致 |
| diff 行窗口化 | 插件给最终 `chunk` 加 `last`；页面只把视口附近的行放入 DOM，视口外等高占位，滚动时交换；选中状态和 hunk 文本取自页面缓存，自动换行时暂时退化为完整渲染 |
| git 操作 loading | `Action.request` 贯穿动作与 `done` 消息；成功、失败和超时都会结束 loading；提示在内容区居中显示 Spinner 与文字，无遮罩、无卡片、`role="status"` |
| 提交/推送/拉取后刷新 | 仓库动作成功后重置 `Sent`，`commit` / `push` / `pull` 都重新下发工作区与暂存区文件列表；已提交文件从暂存区消失 |
| 精简提交区 | 移除 `cursor` 状态字段、页面节点和 `line` / `column` 文案，提交按钮旁不再显示「行 1, 列 1」 |

## 代码结构

| 文件 | 职责 |
| --- | --- |
| `src/lib.rs` | `Plugin` / `Views` 实现、视图状态、动作分发、增量消息 |
| `src/git.rs` | `Git` 命令封装、porcelain 状态解析、`Patch`/`Hunk` 解析、部分暂存补丁生成、分支/pull/push |
| `src/ui.rs` | HTML 片段渲染：折叠上下文、hunk 工具条、分支菜单、右键菜单、命令日志 |
| `src/ui/shell.rs` | 从 `web/` 内联常量 shell，保证视图文档不变 |
| `web/shell.html` / `web/styles.css` / `web/app.js` | 页面外壳与样式、增量打补丁、diff 行窗口化、loading |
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
